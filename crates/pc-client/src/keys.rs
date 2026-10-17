//! The public key the user copies into the Kindle's `authorized_keys`.

use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const NOT_FOUND: &str = "nessuna chiave pubblica trovata";
const STANDARD: [&str; 3] = ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"];

/// With `identity`: its `.pub`, or `ssh-keygen -y` when the `.pub` is
/// missing. Without: the first standard public key in `home/.ssh`.
pub fn public_key(identity: Option<&Path>, home: &Path) -> Result<String, String> {
    match identity {
        Some(identity) => {
            let mut pub_path = OsString::from(identity.as_os_str());
            pub_path.push(".pub");
            if let Ok(text) = fs::read_to_string(&pub_path) {
                return non_empty(&text);
            }
            let out = Command::new("ssh-keygen")
                .arg("-y")
                .arg("-f")
                .arg(identity)
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .map_err(|e| format!("impossibile eseguire ssh-keygen: {e}"))?;
            if !out.status.success() {
                return Err(NOT_FOUND.into());
            }
            non_empty(&String::from_utf8_lossy(&out.stdout))
        }
        None => STANDARD
            .iter()
            .find_map(|name| fs::read_to_string(home.join(".ssh").join(name)).ok())
            .map_or_else(|| Err(NOT_FOUND.into()), |text| non_empty(&text)),
    }
}

fn non_empty(text: &str) -> Result<String, String> {
    let line = text.trim();
    if line.is_empty() { Err(NOT_FOUND.into()) } else { Ok(line.to_string()) }
}
