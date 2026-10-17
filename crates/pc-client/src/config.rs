//! Saved connection settings (`config.toml` in the user's config dir).

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const DEFAULT_PORT: u16 = 2022;
const APP_DIR: &str = "kindle-screenshare";
const FILE: &str = "config.toml";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Kindle host name or IP address.
    pub host: String,
    pub port: u16,
    /// ssh private key; `None` lets ssh use the agent and its default keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<PathBuf>,
}

/// `$XDG_CONFIG_HOME/kindle-screenshare`, else `$HOME/.config/kindle-screenshare`.
pub fn config_dir_from(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    match (xdg.filter(|x| !x.is_empty()), home.filter(|h| !h.is_empty())) {
        (Some(xdg), _) => Some(Path::new(xdg).join(APP_DIR)),
        (None, Some(home)) => Some(Path::new(home).join(".config").join(APP_DIR)),
        (None, None) => None,
    }
}

/// `Ok(None)` when there is no config file yet.
pub fn load(dir: &Path) -> Result<Option<Config>, String> {
    let path = dir.join(FILE);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("impossibile leggere {}: {e}", path.display())),
    };
    let cfg: Config =
        toml::from_str(&text).map_err(|e| format!("impostazioni non valide in {}: {e}", path.display()))?;
    // A hand-edited file gets the same checks as the form.
    let identity = cfg.identity.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
    validate(&cfg.host, &cfg.port.to_string(), &identity, None).map(Some).map_err(|e| {
        let fields: Vec<String> = [e.host, e.port].into_iter().flatten().collect();
        format!("impostazioni non valide in {}: {}", path.display(), fields.join("; "))
    })
}

/// Writes the config atomically, creating the directory if needed.
pub fn save(dir: &Path, cfg: &Config) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let text = toml::to_string(cfg).map_err(io::Error::other)?;
    let tmp = dir.join(format!("{FILE}.tmp"));
    fs::write(&tmp, text)?;
    fs::rename(tmp, dir.join(FILE))
}

/// Per-field messages of a rejected settings form.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldErrors {
    pub host: Option<String>,
    pub port: Option<String>,
}

/// Checks the settings form; `~/` in the key path expands to `home`.
pub fn validate(host: &str, port: &str, identity: &str, home: Option<&Path>) -> Result<Config, FieldErrors> {
    let mut errors = FieldErrors::default();
    let host = host.trim();
    if host.is_empty() {
        errors.host = Some("inserisci l'indirizzo del Kindle".into());
    } else if host.contains(char::is_whitespace) {
        errors.host = Some("l'indirizzo non può contenere spazi".into());
    } else if host.contains('@') {
        errors.host = Some("solo l'indirizzo, senza utente (es. 192.168.1.161)".into());
    }
    let port = match port.trim().parse::<u16>() {
        Ok(p) if p > 0 => Some(p),
        _ => {
            errors.port = Some("porta tra 1 e 65535".into());
            None
        }
    };
    let identity = identity.trim();
    let identity = match (identity, home) {
        ("", _) => None,
        (path, Some(home)) if path.starts_with("~/") => Some(home.join(&path[2..])),
        (path, _) => Some(PathBuf::from(path)),
    };
    match (errors.host.is_none(), port) {
        (true, Some(port)) if errors.port.is_none() => Ok(Config { host: host.to_string(), port, identity }),
        _ => Err(errors),
    }
}
