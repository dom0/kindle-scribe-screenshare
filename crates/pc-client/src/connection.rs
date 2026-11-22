//! Runs the Kindle-side command (fake Kindle now, `ssh … kindle-daemon`
//! later), reads the protocol from its stdout into the shared canvas and
//! restarts it with backoff when it ends.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use protocol::{Message, ProtocolError, VERSION, read_message, write_message};

use crate::canvas::Canvas;
use crate::hud::{Hud, LinkMeter, PingClock};
use crate::sshdiag::explain;

#[derive(Clone, Debug)]
pub enum Status {
    Connecting,
    Connected,
    Disconnected { retry_at: Instant, reason: String },
}

/// State shared between the connection thread and the UI.
pub struct Shared {
    pub canvas: Canvas,
    pub status: Status,
    /// Last non-empty line the command wrote on stderr (shown in Settings).
    pub last_error: Option<String>,
    pub hud: Hud,
}

/// Counts the bytes read through it: the size of each message on the wire.
struct Counting<R> {
    inner: R,
    count: u64,
}

impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count += n as u64;
        Ok(n)
    }
}

/// How often the client tells the daemon it is still there (on FrameEnd).
const PING_INTERVAL: Duration = Duration::from_secs(1);

/// Delay before the next attempt, by number of failed attempts in a row.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(match attempt {
        0 => 500,
        1 => 1000,
        2 => 2000,
        3 => 4000,
        _ => 5000,
    })
}

/// Background connection; dropping it stops the thread and kills the command.
pub struct Connection {
    stop: Arc<AtomicBool>,
    pid: Arc<Mutex<Option<u32>>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.pid.lock().unwrap() {
            kill_group(pid);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// How long the command may stay silent before the connection is dropped.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// Until the first message (`Hello`): covers the ssh handshake.
    pub hello: Duration,
    /// Between any two messages once connected. The sender ends every tick
    /// with `FrameEnd`, so silence means the Kindle side is stuck or gone.
    pub stall: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts { hello: Duration::from_secs(15), stall: Duration::from_secs(5) }
    }
}

pub fn spawn(cmd: Vec<String>, shared: Arc<Mutex<Shared>>, notify: Box<dyn Fn() + Send>) -> Connection {
    spawn_with(cmd, shared, notify, Timeouts::default())
}

pub fn spawn_with(
    cmd: Vec<String>,
    shared: Arc<Mutex<Shared>>,
    notify: Box<dyn Fn() + Send>,
    timeouts: Timeouts,
) -> Connection {
    let stop = Arc::new(AtomicBool::new(false));
    let pid = Arc::new(Mutex::new(None));
    let thread = {
        let (stop, pid) = (Arc::clone(&stop), Arc::clone(&pid));
        std::thread::spawn(move || run(&cmd, &shared, &*notify, &stop, &pid, timeouts))
    };
    Connection { stop, pid, thread: Some(thread) }
}

/// The command runs in its own process group so that everything it starts
/// (a shell's children, ssh helpers) goes away with it.
fn kill_group(pid: u32) {
    // SAFETY: plain kill(2) on the process group we created for the child.
    unsafe {
        libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
    }
}

fn set_status(shared: &Mutex<Shared>, status: Status, notify: &dyn Fn()) {
    shared.lock().unwrap().status = status;
    notify();
}

fn run(
    cmd: &[String],
    shared: &Mutex<Shared>,
    notify: &dyn Fn(),
    stop: &AtomicBool,
    pid: &Mutex<Option<u32>>,
    timeouts: Timeouts,
) {
    let mut attempt = 0u32;
    while !stop.load(Ordering::SeqCst) {
        set_status(shared, Status::Connecting, notify);
        let reason = session(cmd, shared, notify, stop, pid, timeouts, &mut attempt);
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let retry_at = Instant::now() + backoff(attempt);
        attempt = attempt.saturating_add(1);
        set_status(shared, Status::Disconnected { retry_at, reason }, notify);
        while Instant::now() < retry_at && !stop.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// One run of the command, from start to exit. Returns why it ended.
fn session(
    cmd: &[String],
    shared: &Mutex<Shared>,
    notify: &dyn Fn(),
    stop: &AtomicBool,
    pid: &Mutex<Option<u32>>,
    timeouts: Timeouts,
    attempt: &mut u32,
) -> String {
    let Some((program, args)) = cmd.split_first() else {
        return "nessun comando da avviare".into();
    };
    let spawned = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn();
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return format!("impossibile avviare {program}: {e}"),
    };
    {
        // Either Drop sees this pid, or we see its stop flag.
        let mut guard = pid.lock().unwrap();
        *guard = Some(child.id());
        if stop.load(Ordering::SeqCst) {
            kill_group(child.id());
        }
    }
    let child_id = child.id();
    let activity = Activity::new();
    let stderr = child.stderr.take();
    let (fired, end, stderr_text) = std::thread::scope(|scope| {
        let watchdog = scope.spawn(|| watchdog(child_id, &activity, timeouts));
        let stderr_reader = stderr.map(|e| scope.spawn(move || collect_stderr(e, shared)));
        let end = read_loop(&mut child, shared, notify, attempt, &activity);
        activity.done.store(true, Ordering::SeqCst);
        let _ = watchdog.join();
        // Kill the whole group first: grandchildren hold stderr open too.
        kill_group(child_id);
        let text = stderr_reader.map(|h| h.join().unwrap_or_default()).unwrap_or_default();
        (activity.fired.lock().unwrap().take(), end, text)
    });
    *pid.lock().unwrap() = None;
    let status = child.wait();
    match (fired, end) {
        (Some(watchdog), _) => watchdog,
        // A command that ends before Hello (ssh could not connect, daemon
        // missing): ssh's own words, explained, or at least its exit code.
        (None, End { hello: false, eof: true, .. }) => match explain(&stderr_text) {
            Some(explained) => explained.into(),
            None => match status.ok().and_then(|s| s.code()) {
                Some(code) => format!("il comando è terminato prima di rispondere (codice {code})"),
                None => "il comando è stato terminato da un segnale prima di rispondere".into(),
            },
        },
        (None, end) => end.reason,
    }
}

/// Echoes the command's stderr to ours (nothing is lost when started from a
/// terminal), remembers its last line, and returns its tail.
fn collect_stderr(stderr: ChildStderr, shared: &Mutex<Shared>) -> String {
    const KEEP: usize = 4096;
    let mut reader = BufReader::new(stderr);
    let mut text = String::new();
    let mut line = Vec::new();
    while reader.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
        let decoded = String::from_utf8_lossy(&line).trim_end().to_string();
        eprintln!("{decoded}");
        // accept-new's note on the first connection is not an error.
        if !decoded.trim().is_empty() && !decoded.starts_with("Warning: Permanently added") {
            shared.lock().unwrap().last_error = Some(decoded.clone());
            text.push_str(&decoded);
            text.push('\n');
            if text.len() > KEEP {
                let cut = text.len() - KEEP;
                let cut = (cut..text.len()).find(|&i| text.is_char_boundary(i)).unwrap_or(text.len());
                text.drain(..cut);
            }
        }
        line.clear();
    }
    text
}

/// How a read loop ended.
struct End {
    reason: String,
    hello: bool,
    /// The stream ended cleanly (EOF between messages).
    eof: bool,
}

impl End {
    fn from_error(e: ProtocolError, hello: bool) -> End {
        End { eof: matches!(e, ProtocolError::Eof), reason: describe(e), hello }
    }
}

fn read_loop(
    child: &mut Child,
    shared: &Mutex<Shared>,
    notify: &dyn Fn(),
    attempt: &mut u32,
    activity: &Activity,
) -> End {
    let mut stdin = child.stdin.take();
    let mut stdout = Counting { inner: BufReader::new(child.stdout.take().expect("stdout is piped")), count: 0 };
    let mismatch = |reason: String| End { reason, hello: false, eof: false };
    match read_message(&mut stdout) {
        Ok(Message::Hello { version }) if version == VERSION => {}
        Ok(Message::Hello { version }) => {
            return mismatch(format!(
                "versione protocollo incompatibile: il Kindle usa la {version}, il client la {VERSION}"
            ));
        }
        Ok(_) => return mismatch("versione protocollo incompatibile: primo messaggio inatteso".into()),
        Err(e) => return End::from_error(e, false),
    }
    activity.touch();
    activity.hello.store(true, Ordering::SeqCst);
    {
        // Connected: an error from an earlier attempt is history now, and
        // so is its battery (this daemon may not find one).
        let mut shared = shared.lock().unwrap();
        shared.last_error = None;
        shared.canvas.battery = None;
        shared.hud.new_session();
    }
    set_status(shared, Status::Connected, notify);
    let mut last_keyframe_request: Option<Instant> = None;
    let mut last_ping: Option<Instant> = None;
    let mut meter = LinkMeter::new(Instant::now());
    let mut clock = PingClock::default();
    // The daemon starts without stats: ask once the HUD is on, again in
    // every new session.
    let mut stats_asked = false;
    loop {
        let before = stdout.count;
        let msg = match read_message(&mut stdout) {
            Ok(msg) => msg,
            Err(e) => return End::from_error(e, true),
        };
        let now = Instant::now();
        activity.touch();
        meter.message(&msg, (stdout.count - before) as usize);
        let rates = if matches!(msg, Message::FrameEnd { .. }) { meter.roll(now) } else { None };
        let (applied, hud_visible) = {
            let mut shared = shared.lock().unwrap();
            let applied = shared.canvas.apply(&msg);
            let hud = &mut shared.hud;
            match &msg {
                Message::Stats(stats) => {
                    hud.kindle = Some(*stats);
                    if let Some(rtt) = stats.ping_echo.and_then(|echo| clock.rtt(echo, now)) {
                        hud.rtt = Some(rtt);
                    }
                }
                Message::Battery(battery) if hud.session_start.is_none() => {
                    hud.session_start = Some((battery.percent, now));
                }
                _ => {}
            }
            if let Some(rates) = rates {
                hud.push_rates(rates);
            }
            (applied, hud.visible)
        };
        if let Err(e) = applied {
            // At most one request (and one log line) per second.
            if last_keyframe_request.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                last_keyframe_request = Some(Instant::now());
                eprintln!("pc-client: messaggio scartato ({e:?}), chiedo un keyframe");
                if let Some(input) = stdin.as_mut() {
                    let _ = write_message(input, &Message::RequestKeyframe).and_then(|()| input.flush());
                }
            }
        }
        if matches!(msg, Message::FrameEnd { .. }) {
            // Only a session that delivers frames resets the backoff: a
            // daemon dying right after Hello keeps backing off.
            *attempt = 0;
            // Keepalive: the daemon quits after a few seconds without news.
            if last_ping.is_none_or(|t| t.elapsed() >= PING_INTERVAL) {
                last_ping = Some(now);
                if let Some(input) = stdin.as_mut() {
                    let _ = write_message(input, &Message::Ping { seq: clock.next(now) }).and_then(|()| input.flush());
                }
            }
            if hud_visible != stats_asked {
                stats_asked = hud_visible;
                if let Some(input) = stdin.as_mut() {
                    let _ = write_message(input, &Message::WantStats(hud_visible)).and_then(|()| input.flush());
                }
            }
            notify();
        }
    }
}

/// Last sign of life from the command, watched by the watchdog thread.
struct Activity {
    start: Instant,
    last_ms: AtomicU64,
    hello: AtomicBool,
    done: AtomicBool,
    fired: Mutex<Option<String>>,
}

impl Activity {
    fn new() -> Activity {
        Activity {
            start: Instant::now(),
            last_ms: AtomicU64::new(0),
            hello: AtomicBool::new(false),
            done: AtomicBool::new(false),
            fired: Mutex::new(None),
        }
    }

    fn touch(&self) {
        self.last_ms.store(self.start.elapsed().as_millis() as u64, Ordering::SeqCst);
    }

    fn idle(&self) -> Duration {
        self.start.elapsed().saturating_sub(Duration::from_millis(self.last_ms.load(Ordering::SeqCst)))
    }
}

/// Kills the command when it stays silent too long: a blocked read would
/// otherwise keep a dead link "connected" until TCP gives up, hours later.
fn watchdog(pid: u32, activity: &Activity, timeouts: Timeouts) {
    while !activity.done.load(Ordering::SeqCst) {
        let (limit, reason) = if activity.hello.load(Ordering::SeqCst) {
            (timeouts.stall, format!("nessun dato dal Kindle da {}", secs(timeouts.stall)))
        } else {
            (timeouts.hello, format!("nessuna risposta dal Kindle entro {}", secs(timeouts.hello)))
        };
        if activity.idle() > limit {
            *activity.fired.lock().unwrap() = Some(reason);
            kill_group(pid);
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn secs(d: Duration) -> String {
    let s = d.as_secs_f32();
    if s.fract() == 0.0 { format!("{s:.0} s") } else { format!("{s:.1} s") }
}

fn describe(e: ProtocolError) -> String {
    match e {
        ProtocolError::Eof => "il Kindle ha chiuso la connessione".into(),
        ProtocolError::Io(e) => format!("connessione interrotta: {e}"),
        other => format!("dati non validi dal Kindle: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_sequence() {
        let ms: Vec<u128> = (0..=5).map(|a| backoff(a).as_millis()).collect();
        assert_eq!(ms, [500, 1000, 2000, 4000, 5000, 5000]);
    }
}
