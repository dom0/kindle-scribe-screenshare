//! The viewer window: the Kindle screen fitted, rotated and cropped, plus a
//! status overlay while not connected.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::epaint::Vertex;
use eframe::egui::{
    self, Color32, ColorImage, FontId, Key, Mesh, Shape, Stroke, TextureHandle, TextureOptions, ViewportBuilder,
    ViewportCommand, ViewportId,
};

use crate::canvas::{Canvas, DirtyRect, Pointer};
use crate::config;
use crate::connection::{self, Connection, Shared, Status};
use crate::layout::{Crop, place, source_to_window};
use crate::menu::status_badge;
use crate::settings::SettingsForm;
use crate::target::{Source, Startup, startup};

const BACKGROUND: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
const OVERLAY: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 190);
const POINTER_FILL: Color32 = Color32::from_rgb(0xE5, 0x39, 0x35);
const POINTER_RADIUS: f32 = 4.5;
/// A pointer not refreshed for this long is hidden (no "ghost" dot).
const POINTER_TTL: Duration = Duration::from_millis(500);

/// Laser pointer to draw now, if any: only while connected and fresh.
pub fn visible_pointer(pointer: Option<Pointer>, status: &Status, now: Instant) -> Option<(u16, u16)> {
    let p = pointer?;
    if !matches!(status, Status::Connected) {
        return None;
    }
    (now.saturating_duration_since(p.at) <= POINTER_TTL).then_some((p.x, p.y))
}

/// Overlay text for `status`: main line and optional detail; `None` when connected.
pub fn status_lines(status: &Status, now: Instant) -> Option<(String, Option<String>)> {
    match status {
        Status::Connected => None,
        Status::Connecting => Some(("Connessione al Kindle…".to_string(), None)),
        Status::Disconnected { retry_at, reason } => {
            let secs = retry_at.saturating_duration_since(now).as_millis().div_ceil(1000);
            Some((format!("Kindle disconnesso — nuovo tentativo tra {secs} s"), Some(reason.clone())))
        }
    }
}

/// Trilinear filtering: the page is usually shown at a fraction of its size
/// (2480 rows in a few hundred pixels), and mipmaps keep thin lines visible.
pub fn texture_options() -> TextureOptions {
    TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR }
}

/// Window identity and renderer. glow, because egui-wgpu creates textures
/// without mipmaps while egui_glow regenerates them on every upload.
pub fn native_options() -> eframe::NativeOptions {
    eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("Kindle Scribe")
            .with_app_id("kindle-screenshare")
            .with_inner_size([600.0, 800.0]),
        ..Default::default()
    }
}

/// Grey bytes of a canvas region, row by row.
pub fn region_gray(canvas: &Canvas, r: DirtyRect) -> Vec<u8> {
    let mut out = Vec::with_capacity(r.w * r.h);
    for y in r.y..r.y + r.h {
        let start = y * canvas.width + r.x;
        out.extend_from_slice(&canvas.pixels[start..start + r.w]);
    }
    out
}

/// What the UI copies out of the shared state each frame.
enum Upload {
    Nothing,
    Full { size: [usize; 2], gray: Vec<u8>, generation: u64 },
    Partial { rect: DirtyRect, gray: Vec<u8> },
}

/// Everything the window needs to know about where to connect.
pub struct AppSetup {
    pub source: Source,
    pub config_dir: PathBuf,
    pub known_hosts: PathBuf,
    pub daemon: Option<PathBuf>,
    pub home: Option<PathBuf>,
    pub crop: Option<Crop>,
}

const NO_KINDLE: &str = "nessun Kindle configurato: apri Kindle → Impostazioni";

/// What the settings window asked for this frame.
enum FormAction {
    None,
    Save,
    Cancel,
}

pub struct ViewerApp {
    shared: Arc<Mutex<Shared>>,
    texture: Option<TextureHandle>,
    generation: u64,
    ctx: egui::Context,
    setup: AppSetup,
    connection: Option<Connection>,
    manual_disconnect: bool,
    /// Why there is no connection (no terminal when started from the icon).
    notice: Option<String>,
    settings: Option<SettingsForm>,
    info_open: bool,
}

impl ViewerApp {
    pub fn new(ctx: &egui::Context, setup: AppSetup) -> ViewerApp {
        let shared = Shared { canvas: Canvas::new(), status: Status::Connecting, last_error: None };
        let mut app = ViewerApp {
            shared: Arc::new(Mutex::new(shared)),
            texture: None,
            generation: 0,
            ctx: ctx.clone(),
            setup,
            connection: None,
            manual_disconnect: false,
            notice: None,
            settings: None,
            info_open: false,
        };
        app.connect();
        app
    }

    /// (Re)connects to the session's destination, or explains why not.
    pub fn connect(&mut self) {
        self.connection = None;
        self.manual_disconnect = false;
        self.notice = None;
        let setup = &self.setup;
        let loaded = config::load(&setup.config_dir);
        match startup(&setup.source, loaded, &setup.known_hosts, setup.daemon.clone()) {
            Startup::Connect(command) => {
                if !matches!(setup.source, Source::Command(_))
                    && let Some(dir) = setup.known_hosts.parent()
                {
                    // ssh writes known_hosts but does not create its directory.
                    let _ = std::fs::create_dir_all(dir);
                }
                self.shared.lock().unwrap().status = Status::Connecting;
                let repaint = self.ctx.clone();
                let notify = Box::new(move || repaint.request_repaint());
                self.connection = Some(connection::spawn(command, Arc::clone(&self.shared), notify));
            }
            Startup::OpenSettings { error } => {
                self.set_disconnected();
                self.notice = Some(NO_KINDLE.into());
                self.open_settings(error);
            }
            Startup::Notice(notice) => {
                eprintln!("pc-client: {notice}");
                self.set_disconnected();
                self.notice = Some(notice);
            }
        }
    }

    /// Stops on purpose: no reconnect, the last image stays.
    pub fn disconnect(&mut self) {
        self.connection = None;
        self.manual_disconnect = true;
        self.set_disconnected();
    }

    fn set_disconnected(&self) {
        self.shared.lock().unwrap().status = Status::Disconnected { retry_at: Instant::now(), reason: String::new() };
    }

    fn open_settings(&mut self, error: Option<String>) {
        let saved = config::load(&self.setup.config_dir).ok().flatten();
        let mut form = SettingsForm::from_config(saved.as_ref());
        form.cli_note = !matches!(self.setup.source, Source::Config);
        form.last_error = error.or_else(|| self.shared.lock().unwrap().last_error.clone());
        if let Some(home) = &self.setup.home {
            form.refresh_public_key(home);
        }
        self.settings = Some(form);
    }

    fn save_settings(&mut self) {
        let Some(form) = self.settings.as_mut() else {
            return;
        };
        let Some(cfg) = form.submit(self.setup.home.as_deref()) else {
            return;
        };
        if let Err(e) = config::save(&self.setup.config_dir, &cfg) {
            form.last_error = Some(format!("salvataggio non riuscito: {e}"));
            return;
        }
        self.settings = None;
        if self.setup.source == Source::Config && !self.manual_disconnect {
            self.connect();
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, status: &Status) {
        let enabled = self.settings.is_none();
        let connected = self.connection.is_some() && !self.manual_disconnect;
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.add_enabled_ui(enabled, |ui| {
                    ui.menu_button("Kindle", |ui| {
                        if connected {
                            if ui.button("Disconnetti").clicked() {
                                self.disconnect();
                                ui.close();
                            }
                        } else if ui.button("Connetti").clicked() {
                            self.connect();
                            ui.close();
                        }
                        if ui.button("Impostazioni…").clicked() {
                            self.open_settings(None);
                            ui.close();
                        }
                    });
                    ui.menu_button("Vista", |ui| {
                        if ui.button("Schermo intero").clicked() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(true));
                            ui.close();
                        }
                    });
                    ui.menu_button("Aiuto", |ui| {
                        if ui.button("Informazioni").clicked() {
                            self.info_open = true;
                            ui.close();
                        }
                    });
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (text, color) = status_badge(status, self.manual_disconnect);
                    ui.label(text);
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 5.0, color);
                });
            });
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(form) = self.settings.as_mut() else {
            return;
        };
        let home = self.setup.home.clone();
        let builder = ViewportBuilder::default().with_title("Impostazioni").with_inner_size([480.0, 360.0]);
        let action = ctx.show_viewport_immediate(ViewportId::from_hash_of("settings"), builder, |ui, _| {
            let mut action = FormAction::None;
            egui::CentralPanel::default().show(ui, |ui| {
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
                        ui.colored_label(Color32::LIGHT_RED, e);
                        ui.end_row();
                    }
                    ui.label("Porta");
                    ui.text_edit_singleline(&mut form.port);
                    ui.end_row();
                    if let Some(e) = &form.errors.port {
                        ui.label("");
                        ui.colored_label(Color32::LIGHT_RED, e);
                        ui.end_row();
                    }
                    ui.label("Chiave privata");
                    let changed = ui.text_edit_singleline(&mut form.identity).on_hover_text("vuoto: agent e chiavi standard di ssh").changed();
                    ui.end_row();
                    if changed && let Some(home) = &home {
                        form.refresh_public_key(home);
                    }
                });
                ui.add_space(8.0);
                ui.label("Chiave pubblica (da copiare in usbnetlite/etc/dropbear/authorized_keys sul Kindle)");
                let mut shown = match &form.public_key {
                    Ok(key) => key.clone(),
                    Err(e) => e.clone(),
                };
                ui.add(egui::TextEdit::multiline(&mut shown).desired_rows(3).desired_width(f32::INFINITY).interactive(false));
                if let Ok(key) = &form.public_key
                    && ui.button("Copia").clicked()
                {
                    ui.ctx().copy_text(key.clone());
                }
                if let Some(error) = &form.last_error {
                    ui.add_space(8.0);
                    ui.label("Ultimo errore");
                    ui.colored_label(Color32::LIGHT_RED, error);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Salva").clicked() {
                        action = FormAction::Save;
                    }
                    if ui.button("Annulla").clicked() {
                        action = FormAction::Cancel;
                    }
                });
            });
            if ui.ctx().input(|i| i.viewport().close_requested()) {
                action = FormAction::Cancel;
            }
            action
        });
        match action {
            FormAction::Save => self.save_settings(),
            FormAction::Cancel => self.settings = None,
            FormAction::None => {}
        }
    }

    fn info_window(&mut self, ctx: &egui::Context) {
        if !self.info_open {
            return;
        }
        let config_file = self.setup.config_dir.join("config.toml");
        let builder = ViewportBuilder::default().with_title("Informazioni").with_inner_size([400.0, 220.0]);
        let close = ctx.show_viewport_immediate(ViewportId::from_hash_of("info"), builder, |ui, _| {
            let mut close = false;
            egui::CentralPanel::default().show(ui, |ui| {
                ui.heading("Kindle Scribe Screenshare");
                ui.label(format!("Versione {}", env!("CARGO_PKG_VERSION")));
                ui.label("Mostra in tempo reale lo schermo del Kindle Scribe in una finestra da condividere in call.");
                ui.label(format!("Protocollo v{}", protocol::VERSION));
                ui.label(format!("Impostazioni: {}", config_file.display()));
                ui.add_space(8.0);
                close = ui.button("Chiudi").clicked();
            });
            close || ui.ctx().input(|i| i.viewport().close_requested())
        });
        if close {
            self.info_open = false;
        }
    }

    /// Copies changed pixels out under the lock; converts them after.
    fn take_upload(&self) -> (Upload, [usize; 2], protocol::Rotation, Status, Option<Pointer>) {
        let mut shared = self.shared.lock().unwrap();
        let status = shared.status.clone();
        let pointer = shared.canvas.pointer;
        let canvas = &mut shared.canvas;
        let size = [canvas.width, canvas.height];
        let dirty = canvas.take_dirty();
        let upload = if canvas.generation != self.generation && canvas.width > 0 && canvas.height > 0 {
            let all = DirtyRect { x: 0, y: 0, w: canvas.width, h: canvas.height };
            Upload::Full { size, gray: region_gray(canvas, all), generation: canvas.generation }
        } else if let Some(rect) = dirty.filter(|_| self.texture.is_some()) {
            Upload::Partial { rect, gray: region_gray(canvas, rect) }
        } else {
            Upload::Nothing
        };
        (upload, size, canvas.rotation, status, pointer)
    }

    fn draw_overlay(&self, ui: &egui::Ui, area: egui::Rect, status: &Status) {
        if self.manual_disconnect {
            return;
        }
        let lines = match &self.notice {
            Some(notice) => Some((notice.clone(), None)),
            None => status_lines(status, Instant::now()),
        };
        let Some((main, detail)) = lines else {
            return;
        };
        let painter = ui.painter();
        let origin = area.left_top() + egui::vec2(12.0, 12.0);
        let main = painter.layout_no_wrap(main, FontId::proportional(18.0), Color32::WHITE);
        let detail = detail.map(|d| painter.layout_no_wrap(d, FontId::proportional(13.0), Color32::LIGHT_GRAY));
        let width = main.size().x.max(detail.as_ref().map_or(0.0, |d| d.size().x));
        let height = main.size().y + detail.as_ref().map_or(0.0, |d| d.size().y + 4.0);
        let bg = egui::Rect::from_min_size(origin, egui::vec2(width, height)).expand(8.0);
        painter.rect_filled(bg, 6.0, OVERLAY);
        let main_height = main.size().y;
        painter.galley(origin, main, Color32::WHITE);
        if let Some(detail) = detail {
            painter.galley(origin + egui::vec2(0.0, main_height + 4.0), detail, Color32::LIGHT_GRAY);
        }
    }
}

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if ctx.input(|i| i.key_pressed(Key::F11)) {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
        } else if fullscreen && ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        let (upload, size, rotation, status, pointer) = self.take_upload();
        match upload {
            Upload::Full { size, gray, generation } => {
                let image = ColorImage::from_gray(size, &gray);
                self.texture = Some(ui.ctx().load_texture("kindle", image, texture_options()));
                self.generation = generation;
            }
            Upload::Partial { rect, gray } => {
                if let Some(texture) = &mut self.texture {
                    let image = ColorImage::from_gray([rect.w, rect.h], &gray);
                    texture.set_partial([rect.x, rect.y], image, texture_options());
                }
            }
            Upload::Nothing => {}
        }

        // Full screen shows the canvas alone: no menu bar.
        if !fullscreen {
            self.menu_bar(ui, &status);
        }
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, BACKGROUND);
        let placement = place(size[0], size[1], self.setup.crop, rotation, area);
        if let (Some(texture), Some(p)) = (&self.texture, &placement) {
            let mut mesh = Mesh::with_texture(texture.id());
            let corners = [p.rect.left_top(), p.rect.right_top(), p.rect.right_bottom(), p.rect.left_bottom()];
            for (pos, uv) in corners.into_iter().zip(p.uv) {
                mesh.vertices.push(Vertex { pos, uv, color: Color32::WHITE });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3]);
            ui.painter().add(Shape::mesh(mesh));
        }
        if let (Some(at), Some(p)) = (visible_pointer(pointer, &status, Instant::now()), &placement)
            && let Some(center) = source_to_window(p, size[0], size[1], at)
        {
            ui.painter().circle(center, POINTER_RADIUS, POINTER_FILL, Stroke::new(1.2, Color32::WHITE));
            // Repaint soon so a pointer that stops updating disappears.
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        self.draw_overlay(ui, area, &status);
        if matches!(status, Status::Disconnected { .. }) && !self.manual_disconnect {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
        self.settings_window(&ctx);
        self.info_window(&ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Pointer;
    use protocol::{Message, Rotation, Tile};

    #[test]
    fn connected_has_no_overlay() {
        assert_eq!(status_lines(&Status::Connected, Instant::now()), None);
    }

    #[test]
    fn connecting_overlay_text() {
        let lines = status_lines(&Status::Connecting, Instant::now());
        assert_eq!(lines, Some(("Connessione al Kindle…".to_string(), None)));
    }

    #[test]
    fn disconnected_overlay_rounds_seconds_up() {
        let now = Instant::now();
        let status = Status::Disconnected { retry_at: now + Duration::from_millis(500), reason: "chiuso".into() };
        let lines = status_lines(&status, now);
        assert_eq!(
            lines,
            Some(("Kindle disconnesso — nuovo tentativo tra 1 s".to_string(), Some("chiuso".to_string())))
        );
        let late = Status::Disconnected { retry_at: now, reason: String::new() };
        let (main, _) = status_lines(&late, now + Duration::from_secs(2)).unwrap();
        assert_eq!(main, "Kindle disconnesso — nuovo tentativo tra 0 s");
    }

    #[test]
    fn texture_uses_trilinear_mipmaps() {
        // Without mipmaps a ~0.2x view drops 2-px ruled lines and thin strokes.
        let options = texture_options();
        assert_eq!(options.minification, egui::TextureFilter::Linear);
        assert_eq!(options.mipmap_mode, Some(egui::TextureFilter::Linear));
    }

    #[test]
    fn native_options_use_glow_and_pinned_window_identity() {
        // egui-wgpu ignores mipmaps; egui_glow regenerates them on every upload.
        let options = native_options();
        assert_eq!(options.renderer, eframe::Renderer::Glow);
        assert_eq!(options.viewport.title.as_deref(), Some("Kindle Scribe"));
        assert_eq!(options.viewport.app_id.as_deref(), Some("kindle-screenshare"));
    }

    #[test]
    fn pointer_hidden_when_stale_or_disconnected() {
        let now = Instant::now();
        let fresh = Some(Pointer { x: 5, y: 6, at: now });
        assert_eq!(visible_pointer(fresh, &Status::Connected, now + Duration::from_millis(100)), Some((5, 6)));
        assert_eq!(visible_pointer(fresh, &Status::Connected, now + Duration::from_millis(600)), None);
        assert_eq!(visible_pointer(fresh, &Status::Connecting, now), None);
        assert_eq!(visible_pointer(None, &Status::Connected, now), None);
    }

    #[test]
    fn region_gray_extracts_rows() {
        let mut canvas = Canvas::new();
        canvas.apply(&Message::Geometry { width: 4, height: 3, rotation: Rotation::R0 }).unwrap();
        let pixels = (0..12).collect();
        canvas.apply(&Message::Tile(Tile { x: 0, y: 0, w: 4, h: 3, pixels })).unwrap();
        assert_eq!(region_gray(&canvas, DirtyRect { x: 1, y: 1, w: 2, h: 2 }), vec![5, 6, 9, 10]);
    }
}
