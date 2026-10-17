//! Turns ssh's error output into a sentence a person can act on: launched
//! from the desktop icon there is no terminal to read it from.

pub const REFUSED: &str = "il Kindle rifiuta la connessione: avvia Dropbear SSH sul Kindle";
pub const DENIED: &str = "chiave non autorizzata sul Kindle: copia la chiave pubblica (Impostazioni)";
pub const HOST_KEY: &str = "la chiave del Kindle è cambiata: controlla known_hosts";
pub const UNREACHABLE: &str = "Kindle non raggiungibile: è acceso, sul WiFi, con l'indirizzo giusto?";

/// The explanation for the first known failure found in `stderr`.
pub fn explain(stderr: &str) -> Option<&'static str> {
    let text = stderr.to_lowercase();
    let has = |needle: &str| text.contains(needle);
    if has("host key verification failed") || has("remote host identification has changed") {
        Some(HOST_KEY)
    } else if has("connection refused") {
        Some(REFUSED)
    } else if has("permission denied") {
        Some(DENIED)
    } else if has("no route to host") || has("connection timed out") || has("network is unreachable") {
        Some(UNREACHABLE)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_the_common_ssh_failures() {
        let cases = [
            ("ssh: connect to host 1.2.3.4 port 2022: Connection refused", REFUSED),
            ("root@1.2.3.4: Permission denied (publickey).", DENIED),
            ("Host key verification failed.", HOST_KEY),
            ("@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @", HOST_KEY),
            ("ssh: connect to host 1.2.3.4 port 2022: No route to host", UNREACHABLE),
            ("ssh: connect to host 1.2.3.4 port 2022: Connection timed out", UNREACHABLE),
            ("ssh: connect to host 1.2.3.4 port 2022: Network is unreachable", UNREACHABLE),
        ];
        for (stderr, expected) in cases {
            assert_eq!(explain(stderr), Some(expected), "{stderr}");
        }
    }

    #[test]
    fn unknown_text_is_not_explained() {
        assert_eq!(explain("something else went wrong"), None);
        assert_eq!(explain(""), None);
    }
}
