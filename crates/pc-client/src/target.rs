//! Where the session connects to, where the daemon binary is, and what to
//! do at start-up.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::kindle::{KindleTarget, kindle_command};

const DAEMON_NAME: &str = "kindle-daemon";
const DEV_DAEMON: &str = "target/armv7-unknown-linux-musleabihf/release/kindle-daemon";
const MISSING_DAEMON: &str = "demone non trovato: compila con make o reinstalla";

/// The daemon to copy to the Kindle: `--daemon` if given (and nothing else,
/// a wrong path must not be papered over), else the installed copy next to
/// the executable (`<prefix>/share/kindle-screenshare/`), else the
/// development build under `cwd`.
pub fn find_daemon(explicit: Option<&Path>, exe: &Path, cwd: &Path) -> Option<PathBuf> {
    if let Some(path) = explicit {
        return path.is_file().then(|| path.to_path_buf());
    }
    // <prefix>/bin/<exe> → <prefix>/share/kindle-screenshare/ (lexically: no
    // reliance on `..` resolving through the filesystem).
    let installed = exe
        .parent()
        .and_then(Path::parent)
        .map(|prefix| prefix.join("share/kindle-screenshare").join(DAEMON_NAME));
    installed.into_iter().chain([cwd.join(DEV_DAEMON)]).find(|p| p.is_file())
}

/// Where this session's destination comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// `-- COMMAND…` (fake Kindle, development).
    Command(Vec<String>),
    /// `--kindle HOST` (its `daemon` is replaced by the one found at start).
    CliKindle(KindleTarget),
    /// The saved settings.
    Config,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Startup {
    Connect(Vec<String>),
    OpenSettings { error: Option<String> },
    /// Shown on the canvas: there is no terminal when started from the icon.
    Notice(String),
}

pub fn kindle_target(cfg: &Config, known_hosts: &Path, daemon: &Path) -> KindleTarget {
    KindleTarget {
        host: format!("root@{}", cfg.host),
        port: cfg.port,
        identity: cfg.identity.clone(),
        known_hosts: known_hosts.to_path_buf(),
        daemon: daemon.to_path_buf(),
    }
}

pub fn startup(
    source: &Source,
    loaded: Result<Option<Config>, String>,
    known_hosts: &Path,
    daemon: Option<PathBuf>,
) -> Startup {
    match source {
        Source::Command(cmd) => Startup::Connect(cmd.clone()),
        Source::CliKindle(target) => match daemon {
            Some(daemon) => Startup::Connect(kindle_command(&KindleTarget { daemon, ..target.clone() })),
            None => Startup::Notice(MISSING_DAEMON.into()),
        },
        Source::Config => match (loaded, daemon) {
            (Ok(Some(cfg)), Some(daemon)) => Startup::Connect(kindle_command(&kindle_target(&cfg, known_hosts, &daemon))),
            (Ok(Some(_)), None) => Startup::Notice(MISSING_DAEMON.into()),
            (Ok(None), _) => Startup::OpenSettings { error: None },
            (Err(error), _) => Startup::OpenSettings { error: Some(error) },
        },
    }
}
