use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

use pc_client::kindle::{KindleTarget, kindle_command, shell_quote};

fn target(daemon: PathBuf, known_hosts: PathBuf) -> KindleTarget {
    KindleTarget { host: "root@192.168.1.161".into(), port: 2022, identity: None, known_hosts, daemon }
}

#[test]
fn shell_quote_escapes_single_quotes() {
    assert_eq!(shell_quote("a'b"), "'a'\\''b'");
}

#[test]
fn kindle_command_has_batchmode_keepalive_and_known_hosts() {
    let cmd = kindle_command(&target("kd".into(), "kindle-setup/known_hosts".into()));
    assert_eq!(&cmd[..2], ["sh", "-c"]);
    for needle in [
        "'-p' '2022'",
        "'BatchMode=yes'",
        "'ConnectTimeout=10'",
        "'ServerAliveInterval=2'",
        "'ServerAliveCountMax=3'",
        "'StrictHostKeyChecking=accept-new'",
        "'UserKnownHostsFile=kindle-setup/known_hosts'",
        "'root@192.168.1.161'",
        "'exec /tmp/kindle-daemon'",
    ] {
        assert!(cmd[2].contains(needle), "{needle} missing in {}", cmd[2]);
    }
}

#[test]
fn kindle_command_quotes_paths_with_spaces() {
    let cmd = kindle_command(&target("/my dir/kindle daemon".into(), "/my dir/known hosts".into()));
    assert!(cmd[2].contains("< '/my dir/kindle daemon'"), "{}", cmd[2]);
    assert!(cmd[2].contains("'UserKnownHostsFile=\"/my dir/known hosts\"'"), "{}", cmd[2]);
}

#[test]
fn kindle_command_runs_deploy_then_daemon_with_fake_ssh() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("fake-ssh");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join("ssh");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho \"$*\" >> \"$FAKE_SSH_LOG\"\ncase \"$*\" in *'cat > /tmp/kindle-daemon.new'*) cat > \"$FAKE_SSH_UPLOAD\";; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let daemon = dir.join("kindle-daemon");
    std::fs::write(&daemon, b"\x7fELF fake daemon").unwrap();
    let (log, upload) = (dir.join("log"), dir.join("upload"));

    let cmd = kindle_command(&target(daemon.clone(), dir.join("known_hosts")));
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let status = Command::new(&cmd[0])
        .args(&cmd[1..])
        .env("PATH", path)
        .env("FAKE_SSH_LOG", &log)
        .env("FAKE_SSH_UPLOAD", &upload)
        .status()
        .unwrap();
    assert!(status.success());
    let calls: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(String::from).collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(calls[0].contains("cat > /tmp/kindle-daemon.new"), "{calls:?}");
    assert!(calls[1].ends_with("exec /tmp/kindle-daemon"), "{calls:?}");
    assert_eq!(std::fs::read(&upload).unwrap(), b"\x7fELF fake daemon");
}

#[test]
fn missing_daemon_binary_is_reported_at_startup() {
    let out = Command::new(env!("CARGO_BIN_EXE_pc-client"))
        .args(["--kindle", "root@127.0.0.1", "--daemon", "/nonexistent/kindle-daemon"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("demone non trovato"), "stderr: {stderr}");
}
