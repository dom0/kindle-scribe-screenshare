use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use protocol::{Battery, Message, PenPhase, PingEcho, Rotation, Stats, VERSION, read_message, write_message};

use crate::{Frame, Region, TileDiffer};

/// Where the screen comes from: the fake Kindle draws into its frame, the
/// daemon copies the framebuffer into it. The source owns the buffer.
pub trait FrameSource {
    fn capture(&mut self) -> &Frame;
    fn rotation(&self) -> Rotation;
    /// Pen position and phase to report with the next frame (laser pointer).
    fn pointer(&self) -> Option<(u16, u16, PenPhase)> {
        None
    }
    /// Battery charge, if the source knows it.
    fn battery(&self) -> Option<Battery> {
        None
    }
    /// Statistics for the client's HUD, if the source has any.
    fn stats(&self) -> Option<Stats> {
        None
    }
}

/// One client connection: what has been sent so far and what changed since.
pub struct Session {
    tile: usize,
    differ: Option<TileDiffer>,
    geometry: Option<(usize, usize, Rotation)>,
    hello_sent: bool,
    keyframe_pending: bool,
    pen: Option<Message>,
    /// Battery to write with the next send, and the last one queued.
    battery_pending: Option<Battery>,
    battery_last: Option<Battery>,
    /// Stats to send, and the ping to echo with them (number, arrival).
    stats: Option<(Stats, Option<(u32, Instant)>)>,
    last_sent_tiles: usize,
    seq: u32,
}

impl Session {
    pub fn new(tile: usize) -> Session {
        Session {
            tile,
            differ: None,
            geometry: None,
            hello_sent: false,
            keyframe_pending: false,
            pen: None,
            battery_pending: None,
            battery_last: None,
            stats: None,
            last_sent_tiles: 0,
            seq: 0,
        }
    }

    /// Makes the next full send carry every tile again.
    pub fn request_keyframe(&mut self) {
        self.keyframe_pending = true;
    }

    /// Reports the pen with the next send, after Hello and before `FrameEnd`.
    pub fn set_pen(&mut self, x: u16, y: u16, phase: PenPhase) {
        self.pen = Some(Message::Pen { x, y, phase });
    }

    /// Reports the battery with the next send, unless it is the value
    /// already reported: callers may pass every reading.
    pub fn set_battery(&mut self, battery: Battery) {
        if self.battery_last != Some(battery) {
            self.battery_pending = Some(battery);
            self.battery_last = Some(battery);
        }
    }

    /// Reports `stats` with the next send (once; a newer value replaces it),
    /// echoing `ping`. The hold is measured when the stats leave, so the
    /// work in between (framebuffer copy, waiting for a send) is not
    /// counted as network time by the client.
    pub fn set_stats(&mut self, stats: Stats, ping: Option<(u32, Instant)>) {
        self.stats = Some((stats, ping));
    }

    /// How many tiles the last send carried.
    pub fn last_sent_tiles(&self) -> usize {
        self.last_sent_tiles
    }

    /// True until the first send and after `request_keyframe`, until a full
    /// send: the caller must then capture the whole screen.
    pub fn needs_full(&self) -> bool {
        !self.hello_sent || self.keyframe_pending
    }

    /// One capture → diff → send cycle over the whole frame.
    pub fn tick<W: Write>(&mut self, source: &mut dyn FrameSource, out: &mut W) -> io::Result<()> {
        let rotation = source.rotation();
        self.send(source.capture(), rotation, Region::Full, out)
    }

    /// Sends what changed in `region` of `frame`, then `FrameEnd`, then
    /// flushes. A region other than `Full` is treated as `Full` while a full
    /// capture is needed or when the geometry changed.
    pub fn send<W: Write>(&mut self, frame: &Frame, rotation: Rotation, region: Region, out: &mut W) -> io::Result<()> {
        let needs_full = self.needs_full();
        if !self.hello_sent {
            write_message(out, &Message::Hello { version: VERSION })?;
            self.hello_sent = true;
        }
        if let Some((stats, ping)) = self.stats.take() {
            // First and flushed at once: diffing and writing the tiles is
            // not part of the round trip either.
            let now = Instant::now();
            let ping_echo = ping.map(|(seq, at)| PingEcho {
                seq,
                hold_us: u32::try_from(now.saturating_duration_since(at).as_micros()).unwrap_or(u32::MAX),
            });
            write_message(out, &Message::Stats(Stats { ping_echo, ..stats }))?;
            out.flush()?;
        }
        let geometry = (frame.width, frame.height, rotation);
        let geometry_changed = self.geometry != Some(geometry);
        if geometry_changed {
            let too_big = || io::Error::new(io::ErrorKind::InvalidInput, "frame too large");
            write_message(
                out,
                &Message::Geometry {
                    width: u16::try_from(frame.width).map_err(|_| too_big())?,
                    height: u16::try_from(frame.height).map_err(|_| too_big())?,
                    rotation,
                },
            )?;
            let same_size = self.geometry.is_some_and(|(w, h, _)| (w, h) == (frame.width, frame.height));
            match &mut self.differ {
                Some(differ) if same_size => differ.reset(),
                _ => self.differ = Some(TileDiffer::new(frame.width, frame.height, self.tile)),
            }
            self.geometry = Some(geometry);
        }
        let region = if needs_full || geometry_changed { Region::Full } else { region };
        let differ = self.differ.as_mut().expect("differ exists once geometry is sent");
        if region == Region::Full && self.keyframe_pending {
            differ.reset();
            self.keyframe_pending = false;
        }
        let tiles = match region {
            Region::Full => differ.diff(frame),
            Region::Rect(rect) => differ.diff_region(frame, rect),
            Region::Nothing => Vec::new(),
        };
        self.last_sent_tiles = tiles.len();
        for tile in tiles {
            write_message(out, &Message::Tile(tile))?;
        }
        if let Some(pen) = self.pen.take() {
            write_message(out, &pen)?;
        }
        if let Some(battery) = self.battery_pending.take() {
            write_message(out, &Message::Battery(battery))?;
        }
        write_message(out, &Message::FrameEnd { seq: self.seq })?;
        self.seq = self.seq.wrapping_add(1);
        out.flush()
    }
}

/// Flags set by the command reader thread.
pub struct Commands {
    /// Set on every `RequestKeyframe`.
    pub keyframe: Arc<AtomicBool>,
    /// Set when the input ends (EOF or error): the client is gone.
    pub closed: Arc<AtomicBool>,
    /// When the client last sent anything (Ping, RequestKeyframe…).
    pub last_seen: Arc<Mutex<Instant>>,
    /// The client's HUD is on: send `Stats`.
    pub want_stats: Arc<AtomicBool>,
    /// The last `Ping` and when it arrived, until echoed.
    pub last_ping: Arc<Mutex<Option<(u32, Instant)>>>,
}

/// The last ping (number, arrival) if one arrived since the last call.
pub fn take_ping(commands: &Commands) -> Option<(u32, Instant)> {
    commands.last_ping.lock().unwrap().take()
}

/// Reads client commands on a background thread until EOF or an error.
pub fn spawn_command_reader<R: Read + Send + 'static>(mut input: R) -> Commands {
    let commands = Commands {
        keyframe: Arc::new(AtomicBool::new(false)),
        closed: Arc::new(AtomicBool::new(false)),
        last_seen: Arc::new(Mutex::new(Instant::now())),
        want_stats: Arc::new(AtomicBool::new(false)),
        last_ping: Arc::new(Mutex::new(None)),
    };
    let (keyframe, closed) = (Arc::clone(&commands.keyframe), Arc::clone(&commands.closed));
    let last_seen = Arc::clone(&commands.last_seen);
    let (want_stats, last_ping) = (Arc::clone(&commands.want_stats), Arc::clone(&commands.last_ping));
    std::thread::spawn(move || {
        while let Ok(msg) = read_message(&mut input) {
            let now = Instant::now();
            *last_seen.lock().unwrap() = now;
            match msg {
                Message::RequestKeyframe => keyframe.store(true, Ordering::SeqCst),
                Message::WantStats(on) => want_stats.store(on, Ordering::SeqCst),
                Message::Ping { seq } => *last_ping.lock().unwrap() = Some((seq, now)),
                _ => {}
            }
        }
        closed.store(true, Ordering::SeqCst);
    });
    commands
}

/// Calls `on_timeout` (once, from its own thread) when the client has sent
/// nothing for `timeout`. Runs apart from the send loop, so it also fires
/// while a write is blocked on a connection that went silent.
pub fn spawn_client_watchdog(commands: &Commands, timeout: Duration, on_timeout: impl FnOnce() + Send + 'static) {
    let last_seen = Arc::clone(&commands.last_seen);
    std::thread::spawn(move || {
        loop {
            let idle = last_seen.lock().unwrap().elapsed();
            if idle >= timeout {
                on_timeout();
                return;
            }
            std::thread::sleep((timeout - idle).min(Duration::from_millis(100)));
        }
    });
}

pub struct RunConfig {
    pub tile: usize,
    pub fps: u32,
    /// Stop after this many ticks (tests, fake Kindle); `None` runs forever.
    pub max_frames: Option<u64>,
    /// Least time between two `Stats` while the client wants them.
    pub stats_interval: Duration,
}

/// Runs a session at `cfg.fps` until `max_frames`, until the input closes, or
/// until writing fails. Over ssh the client's stdin EOF is often the only sign
/// that it went away, so a closed input ends the session like a broken pipe.
pub fn run<W: Write, R: Read + Send + 'static>(
    source: &mut dyn FrameSource,
    mut out: W,
    input: R,
    cfg: &RunConfig,
) -> io::Result<()> {
    let commands = spawn_command_reader(input);
    let mut session = Session::new(cfg.tile);
    let period = Duration::from_secs_f64(1.0 / f64::from(cfg.fps.max(1)));
    let mut next = Instant::now();
    let mut frames = 0u64;
    let mut last_stats: Option<Instant> = None;
    while cfg.max_frames.is_none_or(|max| frames < max) {
        if commands.closed.load(Ordering::SeqCst) {
            return Ok(());
        }
        if commands.keyframe.swap(false, Ordering::SeqCst) {
            session.request_keyframe();
        }
        let now = Instant::now();
        if commands.want_stats.load(Ordering::SeqCst)
            && last_stats.is_none_or(|t| now.saturating_duration_since(t) >= cfg.stats_interval)
            && let Some(stats) = source.stats()
        {
            last_stats = Some(now);
            session.set_stats(stats, take_ping(&commands));
        }
        if let Some((x, y, phase)) = source.pointer() {
            session.set_pen(x, y, phase);
        }
        if let Some(battery) = source.battery() {
            session.set_battery(battery);
        }
        session.tick(source, &mut out)?;
        frames += 1;
        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else {
            next = now; // running late: don't try to catch up with a burst
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Region;
    use protocol::{Battery, PenPhase, Stats, Tile};
    use std::io::{self, Cursor, Write};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    struct StaticSource {
        frame: Frame,
        rotation: Rotation,
        pointer: Option<(u16, u16, PenPhase)>,
        battery: Option<Battery>,
        stats: Option<Stats>,
    }

    impl StaticSource {
        fn new() -> Self {
            StaticSource {
                frame: Frame::new(128, 64, 130, 255),
                rotation: Rotation::R0,
                pointer: None,
                battery: None,
                stats: None,
            }
        }
    }

    impl FrameSource for StaticSource {
        fn capture(&mut self) -> &Frame {
            &self.frame
        }
        fn rotation(&self) -> Rotation {
            self.rotation
        }
        fn pointer(&self) -> Option<(u16, u16, PenPhase)> {
            self.pointer
        }
        fn battery(&self) -> Option<Battery> {
            self.battery
        }
        fn stats(&self) -> Option<Stats> {
            self.stats
        }
    }

    fn decode_all(bytes: &[u8]) -> Vec<Message> {
        let mut cursor = Cursor::new(bytes);
        let mut out = Vec::new();
        loop {
            match read_message(&mut cursor) {
                Ok(m) => out.push(m),
                Err(protocol::ProtocolError::Eof) => return out,
                Err(e) => panic!("decode: {e}"),
            }
        }
    }

    fn tick(session: &mut Session, source: &mut StaticSource) -> Vec<Message> {
        let mut out = Vec::new();
        session.tick(source, &mut out).unwrap();
        decode_all(&out)
    }

    fn tile_x(m: &Message) -> Option<u16> {
        match m {
            Message::Tile(Tile { x, .. }) => Some(*x),
            _ => None,
        }
    }

    #[test]
    fn first_tick_sends_hello_geometry_keyframe_frameend() {
        let msgs = tick(&mut Session::new(64), &mut StaticSource::new());
        assert_eq!(msgs.len(), 5);
        assert_eq!(msgs[0], Message::Hello { version: protocol::VERSION });
        assert_eq!(msgs[1], Message::Geometry { width: 128, height: 64, rotation: Rotation::R0 });
        assert_eq!(tile_x(&msgs[2]), Some(0));
        assert_eq!(tile_x(&msgs[3]), Some(64));
        assert_eq!(msgs[4], Message::FrameEnd { seq: 0 });
    }

    #[test]
    fn second_tick_without_changes_sends_only_frameend() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        tick(&mut session, &mut source);
        assert_eq!(tick(&mut session, &mut source), vec![Message::FrameEnd { seq: 1 }]);
    }

    #[test]
    fn rotation_change_resends_geometry_and_keyframe() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        tick(&mut session, &mut source);
        source.rotation = Rotation::R90;
        let msgs = tick(&mut session, &mut source);
        assert_eq!(msgs.len(), 4);
        assert_eq!(msgs[0], Message::Geometry { width: 128, height: 64, rotation: Rotation::R90 });
        assert!(tile_x(&msgs[1]).is_some() && tile_x(&msgs[2]).is_some());
        assert!(matches!(msgs[3], Message::FrameEnd { .. }));
    }

    #[test]
    fn request_keyframe_resends_all_tiles() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        tick(&mut session, &mut source);
        session.request_keyframe();
        let msgs = tick(&mut session, &mut source);
        assert_eq!(msgs.len(), 3);
        assert!(tile_x(&msgs[0]).is_some() && tile_x(&msgs[1]).is_some());
        assert!(matches!(msgs[2], Message::FrameEnd { .. }));
    }

    #[test]
    fn send_nothing_is_heartbeat_only() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        tick(&mut session, &mut source);
        let mut out = Vec::new();
        session.send(&source.frame, Rotation::R0, Region::Nothing, &mut out).unwrap();
        assert_eq!(decode_all(&out), vec![Message::FrameEnd { seq: 1 }]);
    }

    #[test]
    fn needs_full_until_first_send_and_after_keyframe_request() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        assert!(session.needs_full());
        tick(&mut session, &mut source);
        assert!(!session.needs_full());
        session.request_keyframe();
        assert!(session.needs_full());
        tick(&mut session, &mut source);
        assert!(!session.needs_full());
    }

    #[test]
    fn region_send_while_full_needed_is_treated_as_full() {
        let (mut session, source) = (Session::new(64), StaticSource::new());
        let mut out = Vec::new();
        let tiny = Region::Rect(crate::Rect { x: 0, y: 0, w: 1, h: 1 });
        session.send(&source.frame, Rotation::R0, tiny, &mut out).unwrap();
        let msgs = decode_all(&out);
        assert_eq!(msgs.len(), 5);
        assert_eq!(msgs[0], Message::Hello { version: protocol::VERSION });
        assert_eq!(msgs[1], Message::Geometry { width: 128, height: 64, rotation: Rotation::R0 });
        assert!(tile_x(&msgs[2]).is_some() && tile_x(&msgs[3]).is_some());
        assert_eq!(msgs[4], Message::FrameEnd { seq: 0 });
    }

    #[test]
    fn pen_is_sent_after_hello_and_before_frame_end() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        session.set_pen(5, 6, PenPhase::Hover);
        let msgs = tick(&mut session, &mut source);
        assert_eq!(msgs[0], Message::Hello { version: protocol::VERSION });
        let n = msgs.len();
        assert_eq!(msgs[n - 2], Message::Pen { x: 5, y: 6, phase: PenPhase::Hover });
        assert_eq!(msgs[n - 1], Message::FrameEnd { seq: 0 });
        assert!(!tick(&mut session, &mut source).iter().any(|m| matches!(m, Message::Pen { .. })), "pen sent twice");
    }

    fn batteries(msgs: &[Message]) -> Vec<Battery> {
        msgs.iter()
            .filter_map(|m| match m {
                Message::Battery(b) => Some(*b),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn battery_is_sent_after_hello_and_only_when_it_changes() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        let full = Battery { percent: 80, charging: false };
        session.set_battery(full);
        let msgs = tick(&mut session, &mut source);
        assert_eq!(msgs[0], Message::Hello { version: protocol::VERSION });
        let n = msgs.len();
        assert_eq!(msgs[n - 2], Message::Battery(full));
        assert_eq!(msgs[n - 1], Message::FrameEnd { seq: 0 });
        session.set_battery(full);
        assert_eq!(batteries(&tick(&mut session, &mut source)), vec![], "unchanged battery sent again");
        let lower = Battery { percent: 79, charging: false };
        session.set_battery(lower);
        assert_eq!(batteries(&tick(&mut session, &mut source)), vec![lower]);
    }

    #[test]
    fn run_sends_source_battery_once() {
        let mut source = StaticSource::new();
        source.battery = Some(Battery { percent: 80, charging: true });
        let mut out = Vec::new();
        let cfg = RunConfig { tile: 64, fps: 1000, max_frames: Some(3), stats_interval: Duration::from_secs(1) };
        run(&mut source, &mut out, OpenInput, &cfg).unwrap();
        assert_eq!(batteries(&decode_all(&out)), vec![Battery { percent: 80, charging: true }]);
    }

    #[test]
    fn run_sends_source_pointer_each_tick() {
        let mut source = StaticSource::new();
        source.pointer = Some((7, 8, PenPhase::Touching));
        let mut out = Vec::new();
        let cfg = RunConfig { tile: 64, fps: 1000, max_frames: Some(2), stats_interval: Duration::from_secs(1) };
        run(&mut source, &mut out, OpenInput, &cfg).unwrap();
        let pens = decode_all(&out).into_iter().filter(|m| matches!(m, Message::Pen { .. })).count();
        assert_eq!(pens, 2);
    }

    #[test]
    fn command_reader_records_want_stats_and_ping() {
        let mut input = Vec::new();
        write_message(&mut input, &Message::WantStats(true)).unwrap();
        write_message(&mut input, &Message::Ping { seq: 7 }).unwrap();
        let (reader, mut writer) = io::pipe().unwrap();
        writer.write_all(&input).unwrap();
        let commands = spawn_command_reader(reader);
        let deadline = Instant::now() + Duration::from_secs(1);
        while commands.last_ping.lock().unwrap().is_none() {
            assert!(Instant::now() < deadline, "ping not recorded within 1 s");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(commands.want_stats.load(Ordering::SeqCst));
        assert_eq!(commands.last_ping.lock().unwrap().map(|(seq, _)| seq), Some(7));
        drop(writer);
    }

    #[test]
    fn take_ping_consumes_the_last_ping() {
        let commands = spawn_command_reader(OpenInput);
        let t0 = Instant::now();
        *commands.last_ping.lock().unwrap() = Some((5, t0));
        assert_eq!(take_ping(&commands), Some((5, t0)));
        assert_eq!(take_ping(&commands), None);
    }

    #[test]
    fn stats_are_sent_once_before_the_tiles() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        let stats = Stats { cpu_total_permille: Some(120), ..Stats::default() };
        session.set_stats(stats, None);
        let msgs = tick(&mut session, &mut source);
        // Right after Hello: the tiles' write time is not part of the hold.
        assert_eq!(msgs[1], Message::Stats(stats));
        assert!(!tick(&mut session, &mut source).iter().any(|m| matches!(m, Message::Stats(_))), "stats sent twice");
    }

    #[test]
    fn stats_hold_is_measured_when_sent() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        session.set_stats(Stats::default(), Some((3, Instant::now())));
        // The daemon's work between building the stats and sending them
        // (the framebuffer copy) is time the ping was held.
        std::thread::sleep(Duration::from_millis(30));
        let echo = stats_of(&tick(&mut session, &mut source))[0].ping_echo.expect("echo");
        assert_eq!(echo.seq, 3);
        assert!(echo.hold_us >= 30_000, "hold {} µs", echo.hold_us);
    }

    #[test]
    fn last_sent_tiles_counts_the_last_send() {
        let (mut session, mut source) = (Session::new(64), StaticSource::new());
        tick(&mut session, &mut source);
        assert_eq!(session.last_sent_tiles(), 2);
        tick(&mut session, &mut source);
        assert_eq!(session.last_sent_tiles(), 0);
    }

    fn stats_of(msgs: &[Message]) -> Vec<Stats> {
        msgs.iter()
            .filter_map(|m| match m {
                Message::Stats(s) => Some(*s),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn run_sends_stats_only_when_wanted() {
        let mut source = StaticSource::new();
        source.stats = Some(Stats { cpu_total_permille: Some(120), ..Stats::default() });
        let cfg = RunConfig { tile: 64, fps: 1000, max_frames: Some(200), stats_interval: Duration::ZERO };
        let mut out = Vec::new();
        run(&mut source, &mut out, OpenInput, &cfg).unwrap();
        assert!(stats_of(&decode_all(&out)).is_empty(), "stats sent without WantStats");

        let (reader, mut writer) = io::pipe().unwrap();
        write_message(&mut writer, &Message::WantStats(true)).unwrap();
        write_message(&mut writer, &Message::Ping { seq: 3 }).unwrap();
        let mut out = Vec::new();
        run(&mut source, &mut out, reader, &cfg).unwrap();
        let stats = stats_of(&decode_all(&out));
        assert!(!stats.is_empty(), "no stats after WantStats");
        assert!(stats.iter().any(|s| s.ping_echo.is_some_and(|e| e.seq == 3)), "no echo of ping 3");
        drop(writer);
    }

    #[test]
    fn command_reader_sets_flag() {
        let mut input = Vec::new();
        write_message(&mut input, &Message::RequestKeyframe).unwrap();
        let flag = spawn_command_reader(Cursor::new(input)).keyframe;
        let deadline = Instant::now() + Duration::from_secs(1);
        while !flag.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "flag not set within 1 s");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Input that stays open forever, like a client that never closes stdin.
    struct OpenInput;

    impl io::Read for OpenInput {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            loop {
                std::thread::park();
            }
        }
    }

    #[test]
    fn watchdog_fires_without_client_messages() {
        let commands = spawn_command_reader(OpenInput);
        let (tx, rx) = std::sync::mpsc::channel();
        spawn_client_watchdog(&commands, Duration::from_millis(100), move || tx.send(()).unwrap());
        rx.recv_timeout(Duration::from_millis(500)).expect("watchdog did not fire");
    }

    #[test]
    fn watchdog_stays_quiet_while_pings_arrive() {
        let (reader, mut writer) = io::pipe().unwrap();
        let commands = spawn_command_reader(reader);
        let (tx, rx) = std::sync::mpsc::channel();
        spawn_client_watchdog(&commands, Duration::from_millis(150), move || tx.send(()).unwrap());
        for _ in 0..10 {
            write_message(&mut writer, &Message::Ping { seq: 0 }).unwrap();
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(rx.try_recv().is_err(), "fired while pings were arriving");
        rx.recv_timeout(Duration::from_millis(600)).expect("did not fire after the pings stopped");
        drop(writer);
    }

    #[test]
    fn command_reader_reports_close() {
        let closed = spawn_command_reader(io::empty()).closed;
        let deadline = Instant::now() + Duration::from_secs(1);
        while !closed.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "close not reported within 1 s");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn run_stops_when_input_closes() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let cfg = RunConfig { tile: 64, fps: 1000, max_frames: None, stats_interval: Duration::from_secs(1) };
            tx.send(run(&mut StaticSource::new(), io::sink(), io::empty(), &cfg).map_err(|e| e.kind())).unwrap();
        });
        let result = rx.recv_timeout(Duration::from_secs(2)).expect("run still going 2 s after input closed");
        assert_eq!(result, Ok(()));
    }

    #[test]
    fn run_stops_after_max_frames() {
        let mut out = Vec::new();
        let cfg = RunConfig { tile: 64, fps: 1000, max_frames: Some(3), stats_interval: Duration::from_secs(1) };
        run(&mut StaticSource::new(), &mut out, OpenInput, &cfg).unwrap();
        let ends = decode_all(&out).iter().filter(|m| matches!(m, Message::FrameEnd { .. })).count();
        assert_eq!(ends, 3);
    }

    struct BrokenWriter;

    impl Write for BrokenWriter {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
    }

    #[test]
    fn run_returns_error_on_broken_writer() {
        let cfg = RunConfig { tile: 64, fps: 1000, max_frames: None, stats_interval: Duration::from_secs(1) };
        let err = run(&mut StaticSource::new(), BrokenWriter, OpenInput, &cfg).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }
}
