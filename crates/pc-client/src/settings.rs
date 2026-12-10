//! The settings form shown in its own window.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, ViewportBuilder, ViewportId};

use crate::config::{Config, DEFAULT_PORT, FieldErrors, validate};
use crate::keys::public_key;

pub struct SettingsForm {
    pub host: String,
    pub port: String,
    pub identity: String,
    pub errors: FieldErrors,
    /// Public key of the private key field; `None` (block hidden) when empty.
    pub public_key: Option<Result<String, String>>,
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
            public_key: None,
            last_error: None,
            cli_note: false,
        }
    }

    /// The form for whatever `config::load` returned; a load error is shown
    /// as «Ultimo errore» before older connection errors.
    pub fn for_loaded(loaded: Result<Option<Config>, String>, error: Option<String>, last_error: Option<String>) -> SettingsForm {
        let (saved, load_error) = match loaded {
            Ok(saved) => (saved, None),
            Err(e) => (None, Some(e)),
        };
        let mut form = SettingsForm::from_config(saved.as_ref());
        form.last_error = error.or(load_error).or(last_error);
        form
    }

    /// Re-reads the public key matching the key field.
    pub fn refresh_public_key(&mut self, home: &Path) {
        let identity = self.identity.trim();
        self.public_key = match identity.strip_prefix("~/") {
            Some(rest) => Some(public_key(&home.join(rest))),
            None if identity.is_empty() => None,
            None => Some(public_key(Path::new(identity))),
        };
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

/// What the settings window asked for this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormAction {
    None,
    Save,
    Cancel,
}

/// The form and what its window asked for, shared with its viewport.
pub struct SettingsWindow {
    pub form: SettingsForm,
    /// Left by the window for the main window's next frame.
    pub action: FormAction,
}

impl SettingsWindow {
    pub fn new(form: SettingsForm) -> SettingsWindow {
        SettingsWindow { form, action: FormAction::None }
    }
}

pub fn settings_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("settings")
}

/// Shows the settings in a deferred viewport, which repaints on its own:
/// COSMIC barely repaints a fully covered main window, and an immediate
/// viewport would only repaint with it. The main window acts on `action`.
pub fn show_settings(ctx: &egui::Context, window: &Arc<Mutex<SettingsWindow>>, home: Option<PathBuf>) {
    let window = Arc::clone(window);
    let builder = ViewportBuilder::default().with_title("Impostazioni").with_inner_size([480.0, 360.0]);
    ctx.show_viewport_deferred(settings_viewport_id(), builder, move |ui, _| {
        let mut window = window.lock().unwrap();
        let (mut action, _) = settings_contents(ui, &mut window.form, home.as_deref());
        if ui.ctx().input(|i| i.viewport().close_requested()) {
            action = FormAction::Cancel;
        }
        if action != FormAction::None {
            window.action = action;
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    });
}

/// The settings window's contents; also returns where the Save/Annulla row
/// ended up, so a test can check it stays on screen.
pub fn settings_contents(ui: &mut egui::Ui, form: &mut SettingsForm, home: Option<&Path>) -> (FormAction, egui::Rect) {
    let mut action = FormAction::None;
    // Buttons first, in a bottom panel, so a long key or error cannot push
    // them out of the window; the rest scrolls.
    let buttons = egui::Panel::bottom("settings_buttons")
        .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(8))
        .show(ui, |ui| {
            // Dialog style, bottom right: «Annulla  Salva».
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save = ui.button("Salva");
                let cancel = ui.button("Annulla");
                if save.clicked() {
                    action = FormAction::Save;
                }
                if cancel.clicked() {
                    action = FormAction::Cancel;
                }
                save.rect.union(cancel.rect)
            })
            .inner
        })
        .inner;
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| form_fields(ui, form, home));
    });
    (action, buttons)
}

fn form_fields(ui: &mut egui::Ui, form: &mut SettingsForm, home: Option<&Path>) {
    ui.heading("Connessione al Kindle");
    if form.cli_note {
        ui.label("avviato da riga di comando: le modifiche valgono dal prossimo avvio");
    }
    egui::Grid::new("settings_grid").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
        ui.label("Indirizzo");
        ui.text_edit_singleline(&mut form.host);
        ui.end_row();
        if let Some(e) = &form.errors.host {
            ui.label("");
            ui.colored_label(ui.visuals().error_fg_color, e);
            ui.end_row();
        }
        ui.label("Porta");
        ui.text_edit_singleline(&mut form.port);
        ui.end_row();
        if let Some(e) = &form.errors.port {
            ui.label("");
            ui.colored_label(ui.visuals().error_fg_color, e);
            ui.end_row();
        }
        ui.label("Chiave privata");
        let changed = ui.text_edit_singleline(&mut form.identity).on_hover_text("vuoto: agent e chiavi standard di ssh").changed();
        ui.end_row();
        if changed && let Some(home) = home {
            form.refresh_public_key(home);
        }
    });
    if let Some(public_key) = &form.public_key {
        ui.add_space(8.0);
        ui.label("Chiave pubblica (da copiare in usbnetlite/etc/dropbear/authorized_keys sul Kindle)");
        let mut shown = match public_key {
            Ok(key) => key.clone(),
            Err(e) => e.clone(),
        };
        ui.add(egui::TextEdit::multiline(&mut shown).desired_rows(3).desired_width(f32::INFINITY).interactive(false));
        if let Ok(key) = public_key
            && ui.button("Copia").clicked()
        {
            ui.ctx().copy_text(key.clone());
        }
    }
    if let Some(error) = &form.last_error {
        ui.add_space(8.0);
        ui.label("Ultimo errore");
        ui.label(egui::RichText::new(error).monospace().color(ui.visuals().error_fg_color));
    }
}

#[cfg(test)]
pub(crate) mod tests {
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

    /// The colours of the text shapes drawn whose words contain `words`.
    fn colours_of(shapes: &[egui::epaint::ClippedShape], words: &str) -> Vec<egui::Color32> {
        shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().contains(words) => Some(t),
                _ => None,
            })
            .flat_map(|t| t.galley.job.sections.iter().map(|section| section.format.color))
            .collect()
    }

    #[test]
    fn errors_are_in_the_theme_red() {
        // Light theme: a fixed light red would be unreadable on the light grey.
        let theme = crate::theme::Theme::fallback(false);
        let ctx = egui::Context::default();
        theme.apply(&ctx, None);
        let mut form = SettingsForm::from_config(None);
        form.port = "abc".into();
        assert_eq!(form.submit(None), None);
        form.last_error = Some("ssh: Connection timed out".into());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 600.0));
        let mut output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            settings_contents(ui, &mut form, None);
        });
        output.textures_delta.clear();
        let port_error = form.errors.port.clone().unwrap();
        for words in [port_error.as_str(), "ssh: Connection timed out"] {
            let colours = colours_of(&output.shapes, words);
            assert!(!colours.is_empty(), "{words:?} not drawn");
            assert!(colours.iter().all(|&c| c == theme.destructive), "{words:?} in {colours:?}");
        }
    }

    #[test]
    fn corrupt_config_error_shows_in_the_form() {
        let form = SettingsForm::for_loaded(Err("impostazioni non valide".into()), None, Some("ssh: old".into()));
        assert_eq!(form.last_error.as_deref(), Some("impostazioni non valide"));
        assert_eq!(form.port, "2022");
        let form = SettingsForm::for_loaded(Ok(None), None, Some("ssh: old".into()));
        assert_eq!(form.last_error.as_deref(), Some("ssh: old"));
    }

    #[test]
    fn save_stays_visible_with_a_long_error_and_key() {
        let mut form = SettingsForm::from_config(None);
        form.public_key = Some(Ok(format!("ssh-rsa {} dmt@pc", "A".repeat(700))));
        form.last_error = Some(
            "impostazioni non valide in /home/dmt/.config/kindle-screenshare/config.toml: TOML parse error at line 1, column 6\n  |\n1 | host = 192.168.1.161\n  |      ^\ninvalid string\nexpected `\"`, `'`"
                .into(),
        );
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 360.0));
        let mut buttons = egui::Rect::NOTHING;
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| buttons = settings_contents(ui, &mut form, None).1);
            output.textures_delta.clear();
        }
        assert!(buttons.is_positive(), "buttons not laid out: {buttons:?}");
        assert!(buttons.max.y <= screen.max.y, "Salva/Annulla below the window: {buttons:?}");
    }

    #[test]
    fn public_key_is_hidden_without_a_private_key() {
        let home = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/unit-tmp/no-identity");
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        std::fs::write(home.join(".ssh/id_rsa.pub"), "ssh-rsa AAAA other@host\n").unwrap();
        std::fs::write(home.join(".ssh/kindle.pub"), "ssh-ed25519 AAAA dmt@pc\n").unwrap();
        let mut form = SettingsForm::from_config(None);
        form.refresh_public_key(&home);
        assert_eq!(form.public_key, None);
        form.identity = "~/.ssh/kindle".into();
        form.refresh_public_key(&home);
        assert_eq!(form.public_key, Some(Ok("ssh-ed25519 AAAA dmt@pc".into())));
    }

    /// One root frame with real (not embedded) viewports; returns the
    /// child viewport's output.
    pub(crate) fn child_viewport(ctx: &egui::Context, id: egui::ViewportId, show: impl FnMut(&mut egui::Ui)) -> egui::ViewportOutput {
        ctx.set_embed_viewports(false);
        let mut output = ctx.run_ui(egui::RawInput::default(), show);
        output.textures_delta.clear();
        output.viewport_output.remove(&id).expect("child viewport not shown")
    }

    /// Runs the child viewport's own frame, with a click on its close button.
    pub(crate) fn close_child(ctx: &egui::Context, id: egui::ViewportId, child: &egui::ViewportOutput) {
        let ui_cb = child.viewport_ui_cb.clone().expect("not a deferred viewport");
        let info = egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() };
        let input = egui::RawInput { viewport_id: id, viewports: [(id, info)].into_iter().collect(), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| ui_cb(ui));
        output.textures_delta.clear();
    }

    #[test]
    fn settings_window_repaints_on_its_own() {
        let ctx = egui::Context::default();
        let window = Arc::new(Mutex::new(SettingsWindow::new(SettingsForm::from_config(None))));
        let child = child_viewport(&ctx, settings_viewport_id(), |ui| show_settings(ui.ctx(), &window, None));
        assert!(child.class == egui::ViewportClass::Deferred, "settings window drawn inside the main window's frame");
        close_child(&ctx, settings_viewport_id(), &child);
        assert_eq!(window.lock().unwrap().action, FormAction::Cancel);
    }

    #[test]
    fn settings_buttons_sit_bottom_right() {
        let mut form = SettingsForm::from_config(None);
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 360.0));
        let mut buttons = egui::Rect::NOTHING;
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| buttons = settings_contents(ui, &mut form, None).1);
            output.textures_delta.clear();
        }
        assert!(buttons.is_positive(), "buttons not laid out: {buttons:?}");
        assert!(screen.max.x - buttons.max.x <= 16.0, "Salva/Annulla not at the right edge: {buttons:?}");
        assert!((8.0..=16.0).contains(&(screen.max.y - buttons.max.y)), "Salva/Annulla not 8 px from the bottom: {buttons:?}");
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
