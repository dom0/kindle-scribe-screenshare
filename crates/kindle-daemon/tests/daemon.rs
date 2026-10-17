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

    fn copy_into(&self, dst: &mut Frame, rect: Rect) {
        copy_rect(&self.buf.lock().unwrap(), &self.geo.lock().unwrap(), dst, rect);
    }
}

type Action = Box<dyn FnOnce()>;

/// On drain number N, feeds the scripted events and runs the action.
struct FakePen {
    drains: usize,
    script: Vec<(usize, Vec<InputEvent>, Option<Action>)>,
}

impl FakePen {
    fn silent() -> FakePen {
        FakePen { drains: 0, script: Vec::new() }
    }
}

impl PenInput for FakePen {
    fn wait(&mut self, timeout: Duration) -> io::Result<()> {
        if !self.script.iter().any(|(at, _, _)| *at == self.drains + 1) {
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
    Commands { keyframe: Arc::new(AtomicBool::new(false)), closed: Arc::new(AtomicBool::new(closed)) }
}

fn config(sched: SchedulerConfig, max_frames: u64) -> DaemonConfig {
    DaemonConfig { tile: 64, sched, ranges: RANGES, max_frames: Some(max_frames) }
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
    let mut pen = FakePen { drains: 0, script: vec![(2, pen_near_at(4200, 5040), None), (4, touch, None)] };
    let mut out = Vec::new();
    run_daemon(&mut FakeScreen::new(white_buffer()), &mut pen, &mut out, &commands(false), &config(sched, 5)).unwrap();
    let pens: Vec<Message> = decode(&out).into_iter().filter(|m| matches!(m, Message::Pen { .. })).collect();
    assert_eq!(pens.first(), Some(&Message::Pen { x: 500, y: 600, phase: PenPhase::Hover }), "{pens:?}");
    let touched = pens.iter().position(|m| matches!(m, Message::Pen { phase: PenPhase::Touching, .. })).expect("no touch");
    assert!(pens[touched..].iter().all(|m| !matches!(m, Message::Pen { phase: PenPhase::Hover, .. })), "{pens:?}");
}
