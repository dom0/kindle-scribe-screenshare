//! The command that deploys the daemon to the Kindle's /tmp and runs it
//! over ssh (report D9, D10, D16).

use std::path::PathBuf;

/// POSIX single-quoting: safe as one word for `sh`.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KindleTarget {
    /// ssh destination, e.g. `root@192.168.1.161`.
    pub host: String,
    pub port: u16,
    pub identity: Option<PathBuf>,
    pub known_hosts: PathBuf,
    /// Local ARM binary copied to the Kindle at every start.
    pub daemon: PathBuf,
}

const DEPLOY: &str =
    "cat > /tmp/kindle-daemon.new && chmod +x /tmp/kindle-daemon.new && mv /tmp/kindle-daemon.new /tmp/kindle-daemon";
const RUN: &str = "exec /tmp/kindle-daemon";

/// `["sh", "-c", script]`: copy the daemon with one ssh session, then
/// replace the shell with a second ssh session that runs it, so the
/// protocol flows over that session's stdin/stdout.
pub fn kindle_command(t: &KindleTarget) -> Vec<String> {
    let mut ssh = vec!["ssh".to_string(), "-p".into(), t.port.to_string()];
    if let Some(identity) = &t.identity {
        ssh.extend(["-i".into(), identity.display().to_string(), "-o".into(), "IdentitiesOnly=yes".into()]);
    }
    // ssh splits UserKnownHostsFile on whitespace unless the value is quoted.
    let known_hosts = t.known_hosts.display().to_string();
    let known_hosts =
        if known_hosts.contains(char::is_whitespace) { format!("\"{known_hosts}\"") } else { known_hosts };
    for option in [
        "BatchMode=yes".to_string(),
        "ConnectTimeout=10".into(),
        "ServerAliveInterval=2".into(),
        "ServerAliveCountMax=3".into(),
        "StrictHostKeyChecking=accept-new".into(),
        format!("UserKnownHostsFile={known_hosts}"),
    ] {
        ssh.extend(["-o".into(), option]);
    }
    ssh.push(t.host.clone());
    let ssh = ssh.iter().map(|a| shell_quote(a)).collect::<Vec<_>>().join(" ");
    let daemon = shell_quote(&t.daemon.display().to_string());
    let script = format!("{ssh} {} < {daemon} && exec {ssh} {}", shell_quote(DEPLOY), shell_quote(RUN));
    vec!["sh".into(), "-c".into(), script]
}
