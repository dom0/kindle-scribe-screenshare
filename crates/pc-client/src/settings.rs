//! The settings form shown in its own window.

use std::path::Path;

use crate::config::{Config, DEFAULT_PORT, FieldErrors, validate};
use crate::keys::public_key;

pub struct SettingsForm {
    pub host: String,
    pub port: String,
    pub identity: String,
    pub errors: FieldErrors,
    pub public_key: Result<String, String>,
    /// Last connection or settings-file error, shown as «Ultimo errore».
    pub last_error: Option<String>,
    /// Started with `--kindle` or `-- COMMAND`: changes apply next start.
    pub cli_note: bool,
}

impl SettingsForm {
    pub fn from_config(cfg: Option<&Config>) -> SettingsForm {
        SettingsForm {
            host: cfg.map(|c| c.host.clone()).unwrap_or_default(),
            port: cfg.map_or(DEFAULT_PORT, |c| c.port).to_string(),
            identity: cfg.and_then(|c| c.identity.as_ref()).map(|p| p.display().to_string()).unwrap_or_default(),
            errors: FieldErrors::default(),
            public_key: Err(String::new()),
            last_error: None,
            cli_note: false,
        }
    }

    /// Re-reads the public key matching the key field (or the default keys).
    pub fn refresh_public_key(&mut self, home: &Path) {
        let identity = self.identity.trim();
        let identity = match identity.strip_prefix("~/") {
            Some(rest) => Some(home.join(rest)),
            None if identity.is_empty() => None,
            None => Some(identity.into()),
        };
        self.public_key = public_key(identity.as_deref(), home);
    }

    /// The config to save, or `None` with `errors` filled in.
    pub fn submit(&mut self, home: Option<&Path>) -> Option<Config> {
        match validate(&self.host, &self.port, &self.identity, home) {
            Ok(cfg) => {
                self.errors = FieldErrors::default();
                Some(cfg)
            }
            Err(errors) => {
                self.errors = errors;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_defaults_to_port_2022() {
        let form = SettingsForm::from_config(None);
        assert_eq!((form.host.as_str(), form.port.as_str(), form.identity.as_str()), ("", "2022", ""));
    }

    #[test]
    fn submit_reports_field_errors_and_keeps_the_form() {
        let mut form = SettingsForm::from_config(None);
        form.port = "abc".into();
        assert_eq!(form.submit(None), None);
        assert!(form.errors.host.is_some() && form.errors.port.is_some());
        assert_eq!(form.port, "abc");
    }

    #[test]
    fn submit_returns_a_config() {
        let cfg = Config { host: "192.168.1.161".into(), port: 2022, identity: Some("/h/.ssh/k".into()) };
        let mut form = SettingsForm::from_config(Some(&cfg));
        assert_eq!(form.identity, "/h/.ssh/k");
        assert_eq!(form.submit(None), Some(cfg));
        assert_eq!(form.errors, FieldErrors::default());
    }
}
