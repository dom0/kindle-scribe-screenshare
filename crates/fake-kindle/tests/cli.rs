use std::io::{Cursor, Read};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use protocol::{Battery, Message, PenPhase, ProtocolError, Rotation, read_message};

const BIN: &str = env!("CARGO_BIN_EXE_fake-kindle");

/// Runs to completion with stdin held open, like the viewer does (a closed
/// stdin would end the session early).
fn run_to_end(args: &[&str]) -> (Vec<Message>, ExitStatus) {
    let mut child = Command::new(BIN).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let _stdin = child.stdin.take();
    let mut stdout = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut stdout).unwrap();
    let status = child.wait().unwrap();
    let mut cursor = Cursor::new(stdout);
    let mut msgs = Vec::new();
    loop {
        match read_message(&mut cursor) {
            Ok(m) => msgs.push(m),
            Err(ProtocolError::Eof) => break,
            Err(e) => panic!("decode: {e}"),
        }
    }
    (msgs, status)
}

/// Tile counts between consecutive FrameEnds, one entry per frame.
fn tiles_per_frame(msgs: &[Message]) -> Vec<usize> {
    let mut counts = vec![0];
    for m in msgs {
        match m {
            Message::Tile(_) => *counts.last_mut().unwrap() += 1,
            Message::FrameEnd { .. } => counts.push(0),
            _ => {}
        }
    }
    counts.pop();
    counts
}

#[test]
fn emits_valid_stream() {
    let (msgs, status) = run_to_end(&["--max-frames", "5", "--fps", "1000"]);
    assert!(status.success());
    assert_eq!(msgs[0], Message::Hello { version: protocol::VERSION });
    assert_eq!(msgs[1], Message::Geometry { width: 1860, height: 2480, rotation: Rotation::R0 });
    let keyframe_area: usize = msgs
        .iter()
        .take_while(|m| !matches!(m, Message::FrameEnd { .. }))
        .filter_map(|m| match m {
            Message::Tile(t) => Some(t.w as usize * t.h as usize),
            _ => None,
        })
        .sum();
    assert_eq!(keyframe_area, 1860 * 2480);
    let ends = msgs.iter().filter(|m| matches!(m, Message::FrameEnd { .. })).count();
    assert_eq!(ends, 5);
}

#[test]
fn writing_changes_some_tiles() {
    let (msgs, status) = run_to_end(&["--scenario", "writing", "--max-frames", "60", "--fps", "1000"]);
    assert!(status.success());
    let counts = tiles_per_frame(&msgs);
    assert_eq!(counts.len(), 60);
    assert!(counts[1..].iter().sum::<usize>() >= 1, "no tile changed after the keyframe");
    assert!(counts[1..].iter().all(|&c| c < 50), "a frame changed too many tiles: {counts:?}");
}

#[test]
fn reports_battery() {
    let (msgs, status) = run_to_end(&["--max-frames", "2", "--fps", "1000", "--battery", "42", "--charging"]);
    assert!(status.success());
    let batteries: Vec<&Message> = msgs.iter().filter(|m| matches!(m, Message::Battery(_))).collect();
    assert_eq!(batteries, vec![&Message::Battery(Battery { percent: 42, charging: true })]);
}

#[test]
fn answers_stats_request() {
    let mut child = Command::new(BIN).args(["--fps", "1000"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    protocol::write_message(&mut stdin, &Message::WantStats(true)).unwrap();
    std::io::Write::flush(&mut stdin).unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let stats = loop {
        assert!(Instant::now() < deadline, "no Stats within 3 s");
        if let Message::Stats(stats) = read_message(&mut stdout).unwrap() {
            break stats;
        }
    };
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(stats.cpu_daemon_permille.is_some(), "{stats:?}");
}

#[test]
fn rotate_scenario_sends_new_geometry() {
    let (msgs, status) = run_to_end(&["--scenario", "rotate", "--max-frames", "150", "--fps", "1000"]);
    assert!(status.success());
    assert!(msgs.iter().any(|m| matches!(m, Message::Geometry { rotation: Rotation::R90, .. })));
}

#[test]
fn exits_when_reader_goes_away() {
    let mut child = Command::new(BIN).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let _stdin = child.stdin.take(); // keep stdin open: the exit must come from stdout
    let mut stdout = child.stdout.take().unwrap();
    assert_eq!(read_message(&mut stdout).unwrap(), Message::Hello { version: protocol::VERSION });
    drop(stdout);
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "exit status {status}");
            return;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("fake-kindle still running 2 s after its reader went away");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn pages_scenario_changes_page_every_3s() {
    let (msgs, status) = run_to_end(&["--scenario", "pages", "--max-frames", "100", "--fps", "1000"]);
    assert!(status.success());
    let counts = tiles_per_frame(&msgs);
    assert!(counts[1..90].iter().all(|&c| c == 0), "page changed before 3 s: {counts:?}");
    assert!(counts[90] > 20, "page change at 3 s sent only {} tiles", counts[90]);
}

#[test]
fn exits_when_input_closes() {
    let mut child = Command::new(BIN).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    assert_eq!(read_message(&mut stdout).unwrap(), Message::Hello { version: protocol::VERSION });
    // Keep reading in the background so only the closed stdin can stop it.
    std::thread::spawn(move || std::io::copy(&mut stdout, &mut std::io::sink()));
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "exit status {status}");
            return;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("fake-kindle still running 2 s after its stdin closed");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn writing_reports_pointer_while_hovering() {
    let (msgs, status) = run_to_end(&["--scenario", "writing", "--max-frames", "60", "--fps", "1000"]);
    assert!(status.success());
    let phases: Vec<PenPhase> = msgs
        .iter()
        .filter_map(|m| match m {
            Message::Pen { phase, .. } => Some(*phase),
            _ => None,
        })
        .collect();
    assert!(phases.contains(&PenPhase::Hover) && phases.contains(&PenPhase::Touching), "{phases:?}");
}
