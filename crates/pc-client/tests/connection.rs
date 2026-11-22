use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pc_client::canvas::Canvas;
use pc_client::connection::{Shared, Status, Timeouts, spawn, spawn_with};
use pc_client::hud::Hud;
use protocol::{Battery, Message, Rotation, Stats, Tile, write_message};

fn fixture(name: &str, msgs: &[Message], trailing: &[u8]) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let mut bytes = Vec::new();
    for m in msgs {
        write_message(&mut bytes, m).unwrap();
    }
    bytes.extend_from_slice(trailing);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn first_frame() -> Vec<Message> {
    vec![
        Message::Hello { version: protocol::VERSION },
        Message::Geometry { width: 128, height: 64, rotation: Rotation::R0 },
        Message::Tile(Tile { x: 0, y: 0, w: 64, h: 64, pixels: vec![0; 64 * 64] }),
        Message::FrameEnd { seq: 0 },
    ]
}

fn sh(script: String) -> Vec<String> {
    vec!["sh".into(), "-c".into(), script]
}

fn shared() -> Arc<Mutex<Shared>> {
    Arc::new(Mutex::new(Shared { canvas: Canvas::new(), status: Status::Connecting, last_error: None, hud: Hud::default() }))
}

fn wait_for(shared: &Arc<Mutex<Shared>>, timeout: Duration, pred: impl Fn(&Shared) -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if pred(&shared.lock().unwrap()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

fn disconnected(s: &Shared) -> bool {
    matches!(s.status, Status::Disconnected { .. })
}

fn reason(s: &Arc<Mutex<Shared>>) -> String {
    match &s.lock().unwrap().status {
        Status::Disconnected { reason, .. } => reason.clone(),
        other => panic!("not disconnected: {other:?}"),
    }
}

#[test]
fn connects_applies_and_reports_disconnect() {
    let path = fixture("connects.bin", &first_frame(), &[]);
    let state = shared();
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let _conn = spawn(
        sh(format!("cat '{}'", path.display())),
        Arc::clone(&state),
        Box::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    );
    assert!(wait_for(&state, Duration::from_secs(3), |s| disconnected(s) && s.canvas.width == 128));
    let s = state.lock().unwrap();
    assert_eq!((s.canvas.width, s.canvas.height), (128, 64));
    assert_eq!(s.canvas.pixels[0], 0);
    assert_eq!(s.canvas.pixels[100], 255);
    assert!(calls.load(Ordering::SeqCst) >= 1);
}

#[test]
fn truncated_stream_keeps_last_frame() {
    let mut cut = Vec::new();
    let half = Message::Tile(Tile { x: 64, y: 0, w: 64, h: 64, pixels: (0..4096).map(|i| i as u8).collect() });
    write_message(&mut cut, &half).unwrap();
    cut.truncate(cut.len() / 2);
    let path = fixture("truncated.bin", &first_frame(), &cut);
    let state = shared();
    let _conn = spawn(sh(format!("cat '{}'", path.display())), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), |s| disconnected(s) && s.canvas.width == 128));
    let s = state.lock().unwrap();
    assert_eq!(s.canvas.pixels[0], 0);
    assert_eq!(s.canvas.pixels[64], 255);
}

#[test]
fn missing_command_reports_disconnected() {
    let state = shared();
    let _conn = spawn(vec!["/nonexistent/kindle-daemon".into()], Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(2), disconnected));
    assert!(!reason(&state).is_empty());
}

#[test]
fn wrong_version_is_rejected() {
    let path = fixture("version.bin", &[Message::Hello { version: 99 }], &[]);
    let state = shared();
    let _conn = spawn(sh(format!("cat '{}'", path.display())), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), disconnected));
    let why = reason(&state);
    assert!(why.contains("versione"), "reason: {why}");
}

#[test]
fn reconnects_after_disconnect() {
    let path = fixture("reconnect.bin", &first_frame(), &[]);
    let counter = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("reconnect-count.txt");
    let _ = std::fs::remove_file(&counter);
    let script = format!("echo x >> '{}'; cat '{}'", counter.display(), path.display());
    let _conn = spawn(sh(script), shared(), Box::new(|| {}));
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let runs = std::fs::read_to_string(&counter).map(|s| s.lines().count()).unwrap_or(0);
        if runs >= 2 {
            break;
        }
        assert!(Instant::now() < deadline, "only {runs} run(s) within 3 s");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn battery_is_cleared_on_new_session() {
    let mut with_battery = first_frame();
    with_battery.insert(3, Message::Battery(Battery { percent: 80, charging: false }));
    let first = fixture("battery-first.bin", &with_battery, &[]);
    let later = fixture("battery-later.bin", &first_frame(), &[]);
    let counter = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("battery-count.txt");
    let _ = std::fs::remove_file(&counter);
    // The first run reports a battery; the next ones (a daemon without one) do not.
    let script = format!(
        "echo x >> '{c}'; if [ $(wc -l < '{c}') -eq 1 ]; then cat '{}'; else cat '{}'; fi",
        first.display(),
        later.display(),
        c = counter.display()
    );
    let state = shared();
    let _conn = spawn(sh(script), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), |s| s.canvas.battery.is_some_and(|b| b.percent == 80)));
    assert!(wait_for(&state, Duration::from_secs(3), |s| {
        let runs = std::fs::read_to_string(&counter).map(|t| t.lines().count()).unwrap_or(0);
        runs >= 2 && s.canvas.width == 128 && s.canvas.battery.is_none()
    }));
}

#[test]
fn drop_kills_child() {
    let path = fixture("drop.bin", &first_frame(), &[]);
    let state = shared();
    let conn = spawn(sh(format!("cat '{}'; sleep 30", path.display())), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), |s| matches!(s.status, Status::Connected)));
    let start = Instant::now();
    drop(conn);
    assert!(start.elapsed() < Duration::from_secs(1), "drop took {:?}", start.elapsed());
}

#[test]
fn stalled_stream_times_out() {
    let path = fixture("stalled.bin", &first_frame(), &[]);
    let state = shared();
    let timeouts = Timeouts { hello: Duration::from_secs(2), stall: Duration::from_millis(300) };
    let _conn = spawn_with(sh(format!("cat '{}'; sleep 30", path.display())), Arc::clone(&state), Box::new(|| {}), timeouts);
    assert!(wait_for(&state, Duration::from_secs(3), disconnected), "still {:?}", state.lock().unwrap().status);
    let why = reason(&state);
    assert!(why.contains("nessun dato"), "reason: {why}");
    assert_eq!(state.lock().unwrap().canvas.pixels[0], 0, "last frame must stay visible");
}

#[test]
fn silent_command_times_out_before_hello() {
    let state = shared();
    let timeouts = Timeouts { hello: Duration::from_millis(300), stall: Duration::from_millis(300) };
    let _conn = spawn_with(sh("sleep 30".into()), Arc::clone(&state), Box::new(|| {}), timeouts);
    assert!(wait_for(&state, Duration::from_secs(3), disconnected), "still {:?}", state.lock().unwrap().status);
    let why = reason(&state);
    assert!(why.contains("nessuna risposta"), "reason: {why}");
}

#[test]
fn command_exiting_before_hello_reports_exit_code() {
    let state = shared();
    let _conn = spawn(sh("exit 255".into()), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), disconnected));
    let why = reason(&state);
    assert!(why.contains("codice 255"), "reason: {why}");
}

#[test]
fn bad_tiles_request_keyframe_at_most_once_per_second() {
    let mut msgs = vec![
        Message::Hello { version: protocol::VERSION },
        Message::Geometry { width: 128, height: 64, rotation: Rotation::R0 },
    ];
    for _ in 0..50 {
        msgs.push(Message::Tile(Tile { x: 100, y: 0, w: 64, h: 64, pixels: vec![0; 64 * 64] }));
    }
    let path = fixture("bad-tiles.bin", &msgs, &[]);
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bad-tiles-requests.bin");
    let _ = std::fs::remove_file(&out);
    let state = shared();
    let timeouts = Timeouts { hello: Duration::from_secs(2), stall: Duration::from_millis(300) };
    let script = format!("cat '{}'; cat > '{}'", path.display(), out.display());
    let conn = spawn_with(sh(script), Arc::clone(&state), Box::new(|| {}), timeouts);
    assert!(wait_for(&state, Duration::from_secs(3), disconnected));
    drop(conn);
    let bytes = std::fs::read(&out).unwrap();
    let mut cursor = std::io::Cursor::new(bytes);
    let mut requests = 0;
    while let Ok(m) = protocol::read_message(&mut cursor) {
        assert_eq!(m, Message::RequestKeyframe);
        requests += 1;
    }
    assert_eq!(requests, 1);
}

#[test]
fn attempts_keep_growing_when_daemon_dies_after_hello() {
    let path = fixture("hello-only.bin", &[Message::Hello { version: protocol::VERSION }], &[]);
    let counter = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("hello-only-count.txt");
    let _ = std::fs::remove_file(&counter);
    let script = format!("echo x >> '{}'; cat '{}'", counter.display(), path.display());
    let conn = spawn(sh(script), shared(), Box::new(|| {}));
    std::thread::sleep(Duration::from_millis(2500));
    drop(conn);
    let runs = std::fs::read_to_string(&counter).map(|s| s.lines().count()).unwrap_or(0);
    assert!(runs <= 3, "{runs} runs in 2.5 s: the backoff restarted at every Hello");
}

#[test]
fn client_pings_the_daemon_while_frames_arrive() {
    let path = fixture("pings.bin", &first_frame(), &[]);
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pings-from-client.bin");
    let _ = std::fs::remove_file(&out);
    let state = shared();
    let timeouts = Timeouts { hello: Duration::from_secs(2), stall: Duration::from_millis(300) };
    let script = format!("cat '{}'; cat > '{}'", path.display(), out.display());
    let conn = spawn_with(sh(script), Arc::clone(&state), Box::new(|| {}), timeouts);
    assert!(wait_for(&state, Duration::from_secs(3), disconnected));
    drop(conn);
    let mut cursor = std::io::Cursor::new(std::fs::read(&out).unwrap());
    let mut pings = 0;
    while let Ok(m) = protocol::read_message(&mut cursor) {
        if matches!(m, Message::Ping { .. }) {
            pings += 1;
        }
    }
    assert_eq!(pings, 1, "one FrameEnd → one ping");
}

/// What the client wrote to the daemon during one session that sends `msgs`.
fn client_output(name: &str, msgs: &[Message], hud_visible: bool) -> Vec<Message> {
    let path = fixture(&format!("{name}.bin"), msgs, &[]);
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-from-client.bin"));
    let _ = std::fs::remove_file(&out);
    let state = shared();
    state.lock().unwrap().hud.visible = hud_visible;
    let timeouts = Timeouts { hello: Duration::from_secs(2), stall: Duration::from_millis(300) };
    let script = format!("cat '{}'; cat > '{}'", path.display(), out.display());
    let conn = spawn_with(sh(script), Arc::clone(&state), Box::new(|| {}), timeouts);
    assert!(wait_for(&state, Duration::from_secs(3), disconnected));
    drop(conn);
    let mut cursor = std::io::Cursor::new(std::fs::read(&out).unwrap());
    std::iter::from_fn(|| protocol::read_message(&mut cursor).ok()).collect()
}

#[test]
fn client_asks_for_stats_when_hud_visible() {
    let wants = |msgs: &[Message]| msgs.iter().filter(|m| matches!(m, Message::WantStats(_))).cloned().collect::<Vec<_>>();
    assert_eq!(wants(&client_output("hud-on", &first_frame(), true)), vec![Message::WantStats(true)]);
    assert_eq!(wants(&client_output("hud-off", &first_frame(), false)), vec![]);
}

#[test]
fn stats_reach_the_hud() {
    let mut msgs = first_frame();
    msgs.push(Message::Battery(Battery { percent: 80, charging: false }));
    msgs.push(Message::Stats(Stats { cpu_total_permille: Some(120), ..Stats::default() }));
    msgs.push(Message::FrameEnd { seq: 1 });
    let path = fixture("stats.bin", &msgs, &[]);
    let state = shared();
    let _conn = spawn(sh(format!("cat '{}'", path.display())), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), |s| s.hud.kindle.is_some()));
    let s = state.lock().unwrap();
    assert_eq!(s.hud.kindle.and_then(|k| k.cpu_total_permille), Some(120));
    assert_eq!(s.hud.session_start.map(|(p, _)| p), Some(80));
}

#[test]
fn ssh_like_failure_is_explained() {
    let state = shared();
    let script = "echo 'ssh: connect to host 1.2.3.4 port 2022: Connection refused' >&2; exit 255".to_string();
    let _conn = spawn(sh(script), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), disconnected));
    assert_eq!(reason(&state), "il Kindle rifiuta la connessione: avvia Dropbear SSH sul Kindle");
    let last = state.lock().unwrap().last_error.clone().unwrap_or_default();
    assert!(last.contains("Connection refused"), "last_error: {last:?}");
}

#[test]
fn known_hosts_warning_is_not_an_error() {
    let path = fixture("warning.bin", &first_frame(), &[]);
    let state = shared();
    let script = format!(
        "echo \"Warning: Permanently added '[1.2.3.4]:2022' (ED25519) to the list of known hosts.\" >&2; cat '{}'",
        path.display()
    );
    let _conn = spawn(sh(script), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), disconnected));
    assert_eq!(state.lock().unwrap().last_error, None);
}

#[test]
fn stale_error_is_cleared_when_a_session_connects() {
    let path = fixture("clears.bin", &first_frame(), &[]);
    let state = shared();
    state.lock().unwrap().last_error = Some("old: Permission denied".into());
    let script = format!("cat '{}'; sleep 30", path.display());
    let _conn = spawn(sh(script), Arc::clone(&state), Box::new(|| {}));
    assert!(wait_for(&state, Duration::from_secs(3), |s| matches!(s.status, Status::Connected)));
    assert!(wait_for(&state, Duration::from_secs(1), |s| s.last_error.is_none()), "stale error kept");
}
