use std::path::{Path, PathBuf};
use std::process::Command;

use pc_client::keys::public_key;

fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("keys-tests").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn keygen(path: &Path) -> String {
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::read_to_string(path.with_extension("pub")).unwrap()
}

/// "ssh-ed25519 AAAA…" without the comment.
fn key_part(line: &str) -> String {
    line.split_whitespace().take(2).collect::<Vec<_>>().join(" ")
}

#[test]
fn reads_the_pub_next_to_the_identity() {
    let dir = tmp("next");
    let pubkey = keygen(&dir.join("k"));
    assert_eq!(public_key(Some(&dir.join("k")), &dir).unwrap(), pubkey.trim());
}

#[test]
fn derives_the_pub_when_missing() {
    let dir = tmp("derive");
    let pubkey = keygen(&dir.join("k"));
    std::fs::remove_file(dir.join("k.pub")).unwrap();
    let derived = public_key(Some(&dir.join("k")), &dir).unwrap();
    assert_eq!(key_part(&derived), key_part(&pubkey));
}

#[test]
fn falls_back_to_standard_names_in_home() {
    let home = tmp("home");
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    let pubkey = keygen(&home.join(".ssh/id_ed25519"));
    assert_eq!(public_key(None, &home).unwrap(), pubkey.trim());
}

#[test]
fn reports_when_nothing_is_found() {
    let home = tmp("empty");
    assert_eq!(public_key(None, &home).unwrap_err(), "nessuna chiave pubblica trovata");
}
