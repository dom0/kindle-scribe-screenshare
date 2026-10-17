use std::path::{Path, PathBuf};

use pc_client::config::Config;
use pc_client::kindle::KindleTarget;
use pc_client::target::{Source, Startup, find_daemon, kindle_target, startup};

fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("target-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
}

fn cfg() -> Config {
    Config { host: "192.168.1.161".into(), port: 2022, identity: None }
}

#[test]
fn find_daemon_prefers_explicit_then_installed_then_dev() {
    let root = tmp("find");
    let exe = root.join("prefix/bin/kindle-screenshare");
    let installed = root.join("prefix/share/kindle-screenshare/kindle-daemon");
    let cwd = root.join("project");
    let dev = cwd.join("target/armv7-unknown-linux-musleabihf/release/kindle-daemon");
    let explicit = root.join("custom/kd");
    assert_eq!(find_daemon(None, &exe, &cwd), None);
    touch(&dev);
    assert_eq!(find_daemon(None, &exe, &cwd), Some(dev.clone()));
    touch(&installed);
    assert_eq!(find_daemon(None, &exe, &cwd), Some(installed.clone()));
    touch(&explicit);
    assert_eq!(find_daemon(Some(&explicit), &exe, &cwd), Some(explicit));
    assert_eq!(find_daemon(Some(&root.join("nope")), &exe, &cwd), None, "a wrong --daemon must not fall back");
}

#[test]
fn startup_connects_with_a_valid_config() {
    let s = startup(&Source::Config, Ok(Some(cfg())), Path::new("/c/known_hosts"), Some("/d/kd".into()));
    let Startup::Connect(cmd) = s else { panic!("{s:?}") };
    assert!(cmd[2].contains("'root@192.168.1.161'") && cmd[2].contains("'/d/kd'"), "{}", cmd[2]);
}

#[test]
fn startup_without_config_opens_settings() {
    let s = startup(&Source::Config, Ok(None), Path::new("/c/known_hosts"), Some("/d/kd".into()));
    assert_eq!(s, Startup::OpenSettings { error: None });
}

#[test]
fn startup_with_bad_config_opens_settings_with_error() {
    let s = startup(&Source::Config, Err("bad toml".into()), Path::new("/c/known_hosts"), Some("/d/kd".into()));
    assert_eq!(s, Startup::OpenSettings { error: Some("bad toml".into()) });
}

#[test]
fn missing_daemon_becomes_a_visible_notice() {
    let s = startup(&Source::Config, Ok(Some(cfg())), Path::new("/c/known_hosts"), None);
    assert_eq!(s, Startup::Notice("demone non trovato: compila con make o reinstalla".into()));
}

#[test]
fn command_source_ignores_the_config() {
    let source = Source::Command(vec!["./fake".into()]);
    let s = startup(&source, Err("bad toml".into()), Path::new("/c/known_hosts"), None);
    assert_eq!(s, Startup::Connect(vec!["./fake".into()]));
}

#[test]
fn kindle_target_uses_root_and_config_values() {
    let c = Config { host: "10.0.0.5".into(), port: 2200, identity: Some("/h/.ssh/k".into()) };
    let t: KindleTarget = kindle_target(&c, Path::new("/c/known_hosts"), Path::new("/d/kd"));
    assert_eq!(t.host, "root@10.0.0.5");
    assert_eq!(t.port, 2200);
    assert_eq!(t.identity, Some(PathBuf::from("/h/.ssh/k")));
    assert_eq!(t.known_hosts, PathBuf::from("/c/known_hosts"));
    assert_eq!(t.daemon, PathBuf::from("/d/kd"));
}
