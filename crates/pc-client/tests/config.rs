use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use pc_client::config::{Config, config_dir_from, load, save, validate};

fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("config-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn config_dir_prefers_xdg_then_home() {
    let x = config_dir_from(Some(OsStr::new("/x")), Some(OsStr::new("/h")));
    assert_eq!(x, Some(PathBuf::from("/x/kindle-screenshare")));
    let h = config_dir_from(None, Some(OsStr::new("/h")));
    assert_eq!(h, Some(PathBuf::from("/h/.config/kindle-screenshare")));
    assert_eq!(config_dir_from(None, None), None);
}

#[test]
fn save_creates_the_directory() {
    let dir = tmp("save").join("kindle-screenshare");
    let cfg = Config { host: "192.168.1.161".into(), port: 2022, identity: Some("/h/.ssh/k".into()) };
    save(&dir, &cfg).unwrap();
    assert!(dir.join("config.toml").is_file());
    assert_eq!(load(&dir).unwrap(), Some(cfg));
}

#[test]
fn missing_file_loads_none() {
    assert_eq!(load(&tmp("missing")).unwrap(), None);
}

#[test]
fn corrupt_config_is_an_error_not_a_panic() {
    let dir = tmp("corrupt");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "host = [").unwrap();
    let err = load(&dir).unwrap_err();
    assert!(!err.is_empty());
}

#[test]
fn validate_rejects_bad_fields() {
    for host in ["", "a b", "root@192.168.1.161"] {
        let e = validate(host, "2022", "", None).unwrap_err();
        assert!(e.host.is_some() && e.port.is_none(), "host {host:?}");
    }
    for port in ["0", "abc", "70000"] {
        let e = validate("kindle", port, "", None).unwrap_err();
        assert!(e.port.is_some() && e.host.is_none(), "port {port:?}");
    }
}

#[test]
fn validate_expands_tilde_and_empty_identity() {
    let cfg = validate(" 192.168.1.161 ", "2022", "~/.ssh/k", Some(Path::new("/h"))).unwrap();
    assert_eq!(cfg, Config { host: "192.168.1.161".into(), port: 2022, identity: Some("/h/.ssh/k".into()) });
    assert_eq!(validate("kindle", "22", "  ", None).unwrap().identity, None);
}

#[test]
fn invalid_values_in_file_are_an_error() {
    let dir = tmp("invalid-values");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), "host = \"\"\nport = 0\n").unwrap();
    assert!(load(&dir).is_err());
    std::fs::write(dir.join("config.toml"), "host = \"kindle\"\nport = 2022\nidentity = \"\"\n").unwrap();
    assert_eq!(load(&dir).unwrap(), Some(Config { host: "kindle".into(), port: 2022, identity: None }));
}
