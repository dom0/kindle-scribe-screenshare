use std::io::{self, Cursor, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kindle_daemon::daemon::{DaemonConfig, PenInput, Screen, run_daemon};
use kindle_daemon::fb::{FbGeometry, copy_rect};
use kindle_daemon::mapping::PenRanges;
use kindle_daemon::pen::{InputEvent, PenTracker};
use kindle_daemon::scheduler::SchedulerConfig;
use protocol::{Message, PenPhase, ProtocolError, Rotation, read_message};
use sender::{Commands, Frame, Rect};

const PORTRAIT: FbGeometry = FbGeometry { width: 1860, height: 2480, stride: 1872, yoffset: 0, virtual_height: 2480, rotate: 3 };
const LANDSCAPE: FbGeometry = FbGeometry { width: 2480, height: 1860, stride: 2480, yoffset: 0, virtual_height: 1860, rotate: 2 };
const RANGES: PenRanges = PenRanges { max_x: 15624, max_y: 20832 };

/// In-RAM framebuffer; switches to `next` geometry at refresh number
/// `switch_at`, or whenever a test writes `geo`.
struct FakeScreen {
    geo: Arc<Mutex<FbGeometry>>,
    buf: Arc<Mutex<Vec<u8>>>,
    refreshes: usize,
    switch_at: Option<(usize, FbGeometry)>,
}

impl FakeScreen {
    fn new(buf: Arc<Mutex<Vec<u8>>>) -> FakeScreen {
        FakeScreen { geo: Arc::new(Mutex::new(PORTRAIT)), buf, refreshes: 0, switch_at: None }
    }
}

fn white_buffer() -> Arc<Mutex<Vec<u8>>> {
    Arc::new(Mutex::new(vec![255; 2480 * 2480]))
}

impl Screen for FakeScreen {
    fn refresh(&mut self) -> io::Result<FbGeometry> {
        self.refreshes += 1;
        if let Some((at, next)) = self.switch_at
            && self.refreshes >= at
        {
            *self.geo.lock().unwrap() = next;
        }
        Ok(*self.geo.lock().unwrap())
    }

    fn current(&mut self) -> io::Result<FbGeometry> {
        Ok(*self.geo.lock().unwrap())
    }

    fn probe(&self, row_step: usize) -> u64 {
        kindle_daemon::fb::sample_rows(&self.buf.lock().unwrap(), &self.geo.lock().unwrap(), row_step)
    }

    fn copy_into(&self, dst: &mut Frame, rect: Rect) {
        copy_rect(&self.buf.lock().unwrap(), &self.geo.lock().unwrap(), dst, rect);
    }
}

type Action = Box<dyn FnOnce()>;

/// On drain number N, feeds the scripted events and runs the action.
struct FakePen {
    drains: usize,
    script: Vec<(usize, Vec<InputEvent>, Option<Action>)>,
    /// Drain numbers after which a finger touch is reported.
    touches: Vec<usize>,
}

impl FakePen {
    fn silent() -> FakePen {
        FakePen { drains: 0, script: Vec::new(), touches: Vec::new() }
    }
}

impl PenInput for FakePen {
    fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        let next = self.drains + 1;
        if !self.script.iter().any(|(at, _, _)| *at == next) && !self.touches.contains(&next) {
            std::thread::sleep(timeout);
        }
        Ok(())
    }

    fn drain(&mut self, tracker: &mut PenTracker) -> io::Result<()> {
        self.drains += 1;
        let now = self.drains;
        for (at, events, action) in self.script.iter_mut() {
            if *at == now {
                for e in events.drain(..) {
                    tracker.feed(e);
                }
                if let Some(f) = action.take() {
                    f();
                }
            }
        }
        Ok(())
    }

    fn take_touch(&mut self) -> io::Result<bool> {
        Ok(self.touches.contains(&self.drains))
    }
}

fn pen_near_at(x: i32, y: i32) -> Vec<InputEvent> {
    vec![
        InputEvent { kind: 1, code: 320, value: 1 },
        InputEvent { kind: 3, code: 0, value: x },
        InputEvent { kind: 3, code: 1, value: y },
        InputEvent { kind: 0, code: 0, value: 0 },
    ]
}

fn commands(closed: bool) -> Commands {
    Commands {
        keyframe: Arc::new(AtomicBool::new(false)),
        closed: Arc::new(AtomicBool::new(closed)),
        last_seen: Arc::new(Mutex::new(Instant::now())),
        want_stats: Arc::new(AtomicBool::new(false)),
        last_ping: Arc::new(Mutex::new(None)),
    }
}

fn config(sched: SchedulerConfig, max_frames: u64) -> DaemonConfig {
    DaemonConfig {
        tile: 64,
        sched,
        ranges: RANGES,
        max_frames: Some(max_frames),
        battery: None,
        battery_interval: Duration::from_secs(30),
        proc_root: "/nonexistent/proc".into(),
        sys_root: "/nonexistent/sys".into(),
        stats_interval: Duration::from_secs(1),
    }
}

fn stats_of(msgs: &[Message]) -> Vec<protocol::Stats> {
    msgs.iter()
        .filter_map(|m| match m {
            Message::Stats(s) => Some(*s),
            _ => None,
        })
        .collect()
}

/// Commands from a client whose HUD is on and that pinged with `seq`.
fn hud_commands(seq: u32) -> Commands {
    let commands = commands(false);
    commands.want_stats.store(true, std::sync::atomic::Ordering::SeqCst);
    *commands.last_ping.lock().unwrap() = Some((seq, Instant::now()));
    commands
}

#[test]
fn no_stats_unless_wanted() {
    let mut out = Vec::new();
    let cfg = DaemonConfig { stats_interval: Duration::ZERO, ..config(fast_full(), 5) };
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut FakePen::silent(), &mut out, &commands(false), &cfg).unwrap();
    assert!(stats_of(&decode(&out)).is_empty());
}

#[test]
fn stats_when_wanted_with_echo_and_copy_times() {
    let mut out = Vec::new();
    let cfg = DaemonConfig { stats_interval: Duration::ZERO, ..config(fast_full(), 4) };
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut FakePen::silent(), &mut out, &hud_commands(9), &cfg).unwrap();
    let stats = stats_of(&decode(&out));
    assert!(!stats.is_empty(), "no stats");
    assert_eq!(stats[0].ping_echo.map(|e| e.seq), Some(9));
    assert!(stats.iter().any(|s| s.copy_full_us.is_some()), "{stats:?}");
}

/// Blackens 8×8 screen pixels at (x, y) of the portrait framebuffer.
fn ink_at(buf: &Arc<Mutex<Vec<u8>>>, x: usize, y: usize) -> Action {
    let buf = Arc::clone(buf);
    Box::new(move || {
        let mut b = buf.lock().unwrap();
        for row in y..y + 8 {
            b[row * 1872 + x..row * 1872 + x + 8].fill(0);
        }
    })
}

fn pen_to(x: i32, y: i32) -> Vec<InputEvent> {
    vec![
        InputEvent { kind: 3, code: 0, value: x },
        InputEvent { kind: 3, code: 1, value: y },
        InputEvent { kind: 0, code: 0, value: 0 },
    ]
}

/// A FakePen whose drains are a tick apart even when scripted, like a hand
/// moving: FakePen alone delivers scripted drains back to back.
struct Paced(FakePen);

impl PenInput for Paced {
    fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        std::thread::sleep(timeout);
        Ok(())
    }

    fn drain(&mut self, tracker: &mut PenTracker) -> io::Result<()> {
        self.0.drain(tracker)
    }

    fn take_touch(&mut self) -> io::Result<bool> {
        self.0.take_touch()
    }
}

fn ink_values(msgs: &[Message]) -> Vec<u16> {
    stats_of(msgs).iter().filter_map(|s| s.ink_latency_ms).collect()
}

#[test]
fn ink_latency_counts_from_pen_down() {
    // A stroke moving 10 px a tick; the Kindle inks each point 3 ticks late.
    let buf = white_buffer();
    let mut down = vec![InputEvent { kind: 1, code: 330, value: 1 }];
    down.extend(pen_near_at(4200, 5040));
    let mut script: Vec<(usize, Vec<InputEvent>, Option<Action>)> = vec![(2, down, None)];
    for m in 0..10 {
        let drain = 2 + m;
        if m > 0 {
            script.push((drain, pen_to(4200 + 84 * m as i32, 5040), None));
        }
        script.push((drain + 3, Vec::new(), Some(ink_at(&buf, 500 + 10 * m, 600))));
    }
    let mut pen = Paced(FakePen { drains: 0, touches: Vec::new(), script });
    let mut out = Vec::new();
    let cfg = DaemonConfig { stats_interval: Duration::ZERO, ..config(SchedulerConfig::default(), 16) };
    run_daemon(&mut FakeScreen::new(buf), &mut pen, &mut out, &hud_commands(1), &cfg).unwrap();
    let values = ink_values(&decode(&out));
    assert!(!values.is_empty(), "no ink delay reported");
    assert!(values.iter().all(|&ms| ms >= 60), "ink 3 ticks (~100 ms) after pen down, got {values:?}");
}

#[test]
fn ink_timer_expires_without_ink() {
    // A touch that inks nothing; unrelated ink appears ~1.5 s later.
    let buf = white_buffer();
    let mut down = vec![InputEvent { kind: 1, code: 330, value: 1 }];
    down.extend(pen_near_at(4200, 5040));
    let up = vec![InputEvent { kind: 1, code: 330, value: 0 }, InputEvent { kind: 0, code: 0, value: 0 }];
    let script = vec![(2, down, None), (4, up, None), (46, pen_to(4284, 5040), Some(ink_at(&buf, 520, 600)))];
    let mut pen = Paced(FakePen { drains: 0, touches: Vec::new(), script });
    let mut out = Vec::new();
    let cfg = DaemonConfig { stats_interval: Duration::ZERO, ..config(SchedulerConfig::default(), 52) };
    run_daemon(&mut FakeScreen::new(buf), &mut pen, &mut out, &hud_commands(1), &cfg).unwrap();
    let values = ink_values(&decode(&out));
    assert!(values.iter().all(|&ms| ms < 1000), "a stale touch timed unrelated ink: {values:?}");
}

#[test]
fn ink_latency_measured_for_a_stroke() {
    let buf = white_buffer();
    let ink = Arc::clone(&buf);
    // A stroke at screen (500, 600): pen down there, and the Kindle inks it.
    let draw: Action = Box::new(move || {
        let mut b = ink.lock().unwrap();
        for y in 600..608 {
            b[y * 1872 + 500..y * 1872 + 508].fill(0);
        }
    });
    let mut stroke = vec![InputEvent { kind: 1, code: 330, value: 1 }];
    stroke.extend(pen_near_at(4200, 5040));
    let mut pen = FakePen { drains: 0, touches: Vec::new(), script: vec![(2, stroke, Some(draw))] };
    let mut out = Vec::new();
    let cfg = DaemonConfig { stats_interval: Duration::ZERO, ..config(SchedulerConfig::default(), 8) };
    run_daemon(&mut FakeScreen::new(buf), &mut pen, &mut out, &hud_commands(1), &cfg).unwrap();
    let stats = stats_of(&decode(&out));
    assert!(stats.iter().any(|s| s.ink_latency_ms.is_some()), "{stats:?}");
}

/// A battery directory with `capacity` 80, read at every tick.
fn battery_config(name: &str, max_frames: u64) -> (DaemonConfig, std::path::PathBuf) {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("battery").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("type"), "Battery\n").unwrap();
    std::fs::write(dir.join("capacity"), "80\n").unwrap();
    std::fs::write(dir.join("status"), "Discharging\n").unwrap();
    let cfg = DaemonConfig { battery: Some(dir.clone()), battery_interval: Duration::ZERO, ..config(fast_full(), max_frames) };
    (cfg, dir)
}

fn batteries(msgs: &[Message]) -> Vec<u8> {
    msgs.iter()
        .filter_map(|m| match m {
            Message::Battery(b) => Some(b.percent),
            _ => None,
        })
        .collect()
}

#[test]
fn daemon_reports_battery_once_then_on_change() {
    let (cfg, dir) = battery_config("change", 4);
    let write_79: Action = Box::new(move || std::fs::write(dir.join("capacity"), "79\n").unwrap());
    let mut pen = FakePen { drains: 0, touches: Vec::new(), script: vec![(2, Vec::new(), Some(write_79))] };
    let mut out = Vec::new();
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut pen, &mut out, &commands(false), &cfg).unwrap();
    let msgs = decode(&out);
    assert_eq!(batteries(&msgs), vec![80, 79]);
    let first_battery = msgs.iter().position(|m| matches!(m, Message::Battery(_))).unwrap();
    let first_end = msgs.iter().position(|m| matches!(m, Message::FrameEnd { .. })).unwrap();
    assert!(first_battery < first_end, "battery not in the first frame");
}

#[test]
fn unreadable_battery_is_skipped() {
    let (cfg, dir) = battery_config("unreadable", 4);
    let remove: Action = Box::new(move || std::fs::remove_file(dir.join("capacity")).unwrap());
    let mut pen = FakePen { drains: 0, touches: Vec::new(), script: vec![(2, Vec::new(), Some(remove))] };
    let mut out = Vec::new();
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut pen, &mut out, &commands(false), &cfg).unwrap();
    assert_eq!(batteries(&decode(&out)), vec![80]);
}

fn fast_full() -> SchedulerConfig {
    SchedulerConfig {
        full_interval_idle: Duration::from_millis(1),
        full_interval_active: Duration::from_millis(1),
        ..Default::default()
    }
}

fn decode(bytes: &[u8]) -> Vec<Message> {
    let mut cursor = Cursor::new(bytes);
    let mut msgs = Vec::new();
    loop {
        match read_message(&mut cursor) {
            Ok(m) => msgs.push(m),
            Err(ProtocolError::Eof) => return msgs,
            Err(e) => panic!("decode: {e}"),
        }
    }
}

/// Tile positions between consecutive FrameEnds, one entry per frame.
fn frames(msgs: &[Message]) -> Vec<Vec<(u16, u16)>> {
    let mut out = vec![Vec::new()];
    for m in msgs {
        match m {
            Message::Tile(t) => out.last_mut().unwrap().push((t.x, t.y)),
            Message::FrameEnd { .. } => out.push(Vec::new()),
            _ => {}
        }
    }
    out.pop();
    out
}

fn tile_area(msgs: &[Message]) -> usize {
    msgs.iter()
        .filter_map(|m| match m {
            Message::Tile(t) => Some(t.w as usize * t.h as usize),
            _ => None,
        })
        .sum()
}

#[test]
fn daemon_sends_keyframe_then_heartbeats() {
    let mut out = Vec::new();
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut FakePen::silent(), &mut out, &commands(false), &config(fast_full(), 3)).unwrap();
    let msgs = decode(&out);
    assert_eq!(msgs[0], Message::Hello { version: protocol::VERSION });
    assert_eq!(msgs[1], Message::Geometry { width: 1860, height: 2480, rotation: Rotation::R0 });
    assert_eq!(tile_area(&msgs), 1860 * 2480);
    assert_eq!(frames(&msgs).len(), 3);
}

#[test]
fn pen_movement_sends_only_window_tiles() {
    let buf = white_buffer();
    let screen_buf = Arc::clone(&buf);
    let pen_buf = Arc::clone(&buf);
    let sched = SchedulerConfig {
        full_interval_idle: Duration::from_secs(10),
        full_interval_active: Duration::from_secs(10),
        ..Default::default()
    };
    let mut pen = FakePen {
        drains: 0,
        touches: Vec::new(),
        script: vec![(
            2,
            pen_near_at(4200, 5040),
            Some(Box::new(move || {
                let mut b = pen_buf.lock().unwrap();
                b[610 * 1872 + 510] = 0;
                b[2000 * 1872 + 1500] = 0;
            })),
        )],
    };
    let mut out = Vec::new();
    run_daemon(&mut FakeScreen::new(screen_buf), &mut pen, &mut out, &commands(false), &config(sched, 3)).unwrap();
    let per_frame = frames(&decode(&out));
    assert_eq!(per_frame.len(), 3);
    assert_eq!(per_frame[1], vec![(448, 576)]);
    assert!(per_frame[1..].iter().flatten().all(|&t| t != (1472, 1984)), "{per_frame:?}");
}

#[test]
fn geometry_change_sends_new_geometry_and_keyframe() {
    let mut screen = FakeScreen::new(white_buffer());
    screen.switch_at = Some((3, LANDSCAPE));
    let mut out = Vec::new();
    run_daemon(&mut screen, &mut FakePen::silent(), &mut out, &commands(false), &config(fast_full(), 3)).unwrap();
    let msgs = decode(&out);
    let at = msgs
        .iter()
        .position(|m| *m == Message::Geometry { width: 2480, height: 1860, rotation: Rotation::R0 })
        .expect("no landscape geometry");
    let next_end = msgs[at..].iter().position(|m| matches!(m, Message::FrameEnd { .. })).unwrap() + at;
    assert_eq!(tile_area(&msgs[at..next_end]), 2480 * 1860);
}

#[test]
fn daemon_exits_when_commands_closed() {
    let start = Instant::now();
    let mut out = Vec::new();
    let cfg = DaemonConfig { max_frames: None, ..config(SchedulerConfig::default(), 0) };
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut FakePen::silent(), &mut out, &commands(true), &cfg).unwrap();
    assert!(start.elapsed() < Duration::from_millis(100), "took {:?}", start.elapsed());
}

/// Records when each flush (one per send) happens.
struct FlushTimes(Vec<Instant>);

impl Write for FlushTimes {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.push(Instant::now());
        Ok(())
    }
}

#[test]
fn heartbeat_at_least_every_second() {
    let mut times = FlushTimes(Vec::new());
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut FakePen::silent(), &mut times, &commands(false), &config(SchedulerConfig::default(), 4)).unwrap();
    assert_eq!(times.0.len(), 4);
    for pair in times.0.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(gap <= Duration::from_millis(1100), "gap {gap:?}");
    }
}

#[test]
fn rotation_while_active_forces_full_before_any_window() {
    let screen = FakeScreen::new(white_buffer());
    let geo = Arc::clone(&screen.geo);
    let sched = SchedulerConfig {
        full_interval_idle: Duration::from_secs(10),
        full_interval_active: Duration::from_secs(10),
        ..Default::default()
    };
    let mut pen = FakePen {
        drains: 0,
        touches: Vec::new(),
        script: vec![
            (2, pen_near_at(4200, 5040), None),
            (3, Vec::new(), Some(Box::new(move || *geo.lock().unwrap() = LANDSCAPE))),
        ],
    };
    let mut screen = screen;
    let mut out = Vec::new();
    run_daemon(&mut screen, &mut pen, &mut out, &commands(false), &config(sched, 3)).unwrap();
    let msgs = decode(&out);
    let ends: Vec<usize> =
        msgs.iter().enumerate().filter(|(_, m)| matches!(m, Message::FrameEnd { .. })).map(|(i, _)| i).collect();
    assert_eq!(ends.len(), 3);
    let third = &msgs[ends[1] + 1..ends[2]];
    assert_eq!(third.first(), Some(&Message::Geometry { width: 2480, height: 1860, rotation: Rotation::R0 }), "{:?}", &third[..third.len().min(2)]);
    assert_eq!(tile_area(third), 2480 * 1860);
}

#[test]
fn hovering_pen_sends_pointer_then_hides_on_touch() {
    let sched = SchedulerConfig {
        full_interval_idle: Duration::from_secs(10),
        full_interval_active: Duration::from_secs(10),
        ..Default::default()
    };
    let touch = vec![InputEvent { kind: 1, code: 330, value: 1 }, InputEvent { kind: 0, code: 0, value: 0 }];
    let mut pen = FakePen { drains: 0, touches: Vec::new(), script: vec![(2, pen_near_at(4200, 5040), None), (4, touch, None)] };
    let mut out = Vec::new();
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut pen, &mut out, &commands(false), &config(sched, 5)).unwrap();
    let pens: Vec<Message> = decode(&out).into_iter().filter(|m| matches!(m, Message::Pen { .. })).collect();
    assert_eq!(pens.first(), Some(&Message::Pen { x: 500, y: 600, phase: PenPhase::Hover }), "{pens:?}");
    let touched = pens.iter().position(|m| matches!(m, Message::Pen { phase: PenPhase::Touching, .. })).expect("no touch");
    assert!(pens[touched..].iter().all(|m| !matches!(m, Message::Pen { phase: PenPhase::Hover, .. })), "{pens:?}");
}

/// Keeps the bytes and the instant of each flush (one per send).
struct Recorder {
    bytes: Vec<u8>,
    flushes: Vec<(Instant, usize)>,
}

impl Write for Recorder {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.flushes.push((Instant::now(), self.bytes.len()));
        Ok(())
    }
}

#[test]
fn touch_then_page_change_sends_full_within_150ms() {
    let buf = white_buffer();
    let page_buf = Arc::clone(&buf);
    let changed_at = Arc::new(Mutex::new(None));
    let mark = Arc::clone(&changed_at);
    let sched = SchedulerConfig {
        full_interval_idle: Duration::from_secs(10),
        full_interval_active: Duration::from_secs(10),
        ..Default::default()
    };
    let new_page: Action = Box::new(move || {
        let mut b = page_buf.lock().unwrap();
        for y in 300..900 {
            b[y * 1872 + 100..y * 1872 + 1700].fill(0);
        }
        *mark.lock().unwrap() = Some(Instant::now());
    });
    let mut pen = FakePen { drains: 0, script: vec![(5, Vec::new(), Some(new_page))], touches: vec![2] };
    let mut rec = Recorder { bytes: Vec::new(), flushes: Vec::new() };
    let start = Instant::now();
    run_daemon(&mut FakeScreen::new(buf), &mut pen, &mut rec, &commands(false), &config(sched, 2)).unwrap();
    assert!(start.elapsed() < Duration::from_secs(2), "the page change waited for the 10 s full scan");
    let changed = changed_at.lock().unwrap().expect("page never changed");
    let (sent_at, _) = rec.flushes[1];
    assert!(sent_at.duration_since(changed) < Duration::from_millis(150), "{:?}", sent_at.duration_since(changed));
    let second = frames(&decode(&rec.bytes[rec.flushes[0].1..]));
    assert!(second[0].contains(&(128, 320)), "page tiles missing: {:?}", &second[0][..second[0].len().min(5)]);
}
