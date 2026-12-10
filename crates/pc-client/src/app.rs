//! The viewer window: the Kindle screen fitted, rotated and cropped, plus a
//! status overlay while not connected.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::epaint::Vertex;
use eframe::egui::{
    self, Color32, ColorImage, FontId, Key, Mesh, Shape, Stroke, TextureHandle, TextureOptions, ViewportBuilder,
    ViewportCommand, ViewportId,
};

use crate::canvas::{Canvas, DirtyRect, Pointer};
use crate::config;
use crate::desktop::Current;
use crate::connection::{self, Connection, Shared, Status};
use crate::hud::{Hud, draw_hud, hud_lines};
use crate::icons::Icon;
use crate::layout::{Crop, place, source_to_window};
use crate::menu::{Bar, BarAction, bar, battery_badge, status_badge};
use crate::settings::{FormAction, SettingsForm, SettingsWindow, settings_viewport_id, show_settings};
use crate::target::{Source, Startup, startup};

/// The warning icon's size in the status box.
const WARNING: f32 = 16.0;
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

/// Shows or hides the HUD (F12 and the bar's HUD button).
pub fn toggle_hud(shared: &Mutex<Shared>) {
    let hud = &mut shared.lock().unwrap().hud;
    hud.visible = !hud.visible;
}

/// Top left of the status overlay: below the HUD when it is shown, so the
/// last values stay readable while disconnected.
pub fn overlay_origin(area: egui::Rect, hud: Option<egui::Rect>) -> egui::Pos2 {
    let top = hud.map_or(area.top(), |h| h.bottom());
    egui::pos2(area.left() + 12.0, top + 12.0)
}

/// Whether the status box carries the warning icon: only while disconnected.
pub fn overlay_warns(status: &Status) -> bool {
    matches!(status, Status::Disconnected { .. })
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
    /// `--daemon`, if given.
    pub daemon: Option<PathBuf>,
    pub exe: PathBuf,
    pub cwd: PathBuf,
    pub home: Option<PathBuf>,
    pub crop: Option<Crop>,
}

impl AppSetup {
    /// Looked up at every connect: after `make` or a reinstall, Connetti
    /// finds the daemon without restarting the app.
    pub fn find_daemon(&self) -> Option<PathBuf> {
        crate::target::find_daemon(self.daemon.as_deref(), &self.exe, &self.cwd)
    }
}

/// The Info window's size: room for its lines in the desktop's font, which may be taller than egui's.
pub const INFO_SIZE: [f32; 2] = [400.0, 260.0];

/// The Info window's viewport.
pub fn info_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("info")
}

/// The Info window, deferred like the settings (see `show_settings`); sets
/// `closed` for the main window's next frame.
pub fn show_info(ctx: &egui::Context, closed: &Arc<AtomicBool>, config_file: PathBuf) {
    let closed = Arc::clone(closed);
    let builder = ViewportBuilder::default().with_title("Informazioni").with_inner_size(INFO_SIZE);
    ctx.show_viewport_deferred(info_viewport_id(), builder, move |ui, _| {
        let (close, _) = info_contents(ui, &config_file);
        if close || ui.ctx().input(|i| i.viewport().close_requested()) {
            closed.store(true, Ordering::SeqCst);
            ui.ctx().request_repaint_of(ViewportId::ROOT);
        }
    });
}

/// The Info window's contents: whether Chiudi was clicked, and where it is.
pub fn info_contents(ui: &mut egui::Ui, config_file: &Path) -> (bool, egui::Rect) {
    let mut close = false;
    // Dialog style: the button in its own bar, bottom right.
    let button = egui::Panel::bottom("info_buttons")
        .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(8))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let response = ui.button("Chiudi");
                close = response.clicked();
                response.rect
            })
            .inner
        })
        .inner;
    egui::CentralPanel::default().show(ui, |ui| {
        ui.heading("Kindle Scribe Screenshare");
        ui.label(format!("Versione {}", env!("CARGO_PKG_VERSION")));
        ui.label("Mostra in tempo reale lo schermo del Kindle Scribe in una finestra da condividere in call.");
        ui.label(format!("Protocollo v{}", protocol::VERSION));
        ui.label(format!("Impostazioni: {}", config_file.display()));
    });
    (close, button)
}

/// Canvas notice while the settings are missing or broken.
pub fn settings_notice(invalid: bool) -> &'static str {
    if invalid {
        "impostazioni non valide: correggile nelle Impostazioni, dal menu in alto a destra"
    } else {
        "nessun Kindle configurato: apri le Impostazioni dal menu in alto a destra"
    }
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
    settings: Option<Arc<Mutex<SettingsWindow>>>,
    /// Open Info window; the flag is set when it asks to close.
    info: Option<Arc<AtomicBool>>,
    /// The desktop's look, followed while the window is open.
    look: Current,
}

impl ViewerApp {
    pub fn new(ctx: &egui::Context, setup: AppSetup, look: Current) -> ViewerApp {
        let shared = Shared { canvas: Canvas::new(), status: Status::Connecting, last_error: None, hud: Hud::default() };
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
            info: None,
            look,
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
        match startup(&setup.source, loaded, &setup.known_hosts, setup.find_daemon()) {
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
                self.notice = Some(settings_notice(error.is_some()).into());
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
        let last_error = self.shared.lock().unwrap().last_error.clone();
        let mut form = SettingsForm::for_loaded(config::load(&self.setup.config_dir), error, last_error);
        form.cli_note = !matches!(self.setup.source, Source::Config);
        if let Some(home) = &self.setup.home {
            form.refresh_public_key(home);
        }
        self.settings = Some(Arc::new(Mutex::new(SettingsWindow::new(form))));
    }

    fn save_settings(&mut self) {
        let Some(window) = self.settings.clone() else {
            return;
        };
        let saved = {
            let form = &mut window.lock().unwrap().form;
            match form.submit(self.setup.home.as_deref()) {
                None => false,
                Some(cfg) => match config::save(&self.setup.config_dir, &cfg) {
                    Ok(()) => true,
                    Err(e) => {
                        form.last_error = Some(format!("salvataggio non riuscito: {e}"));
                        false
                    }
                },
            }
        };
        if !saved {
            // Show the field errors now, not at the window's next event.
            self.ctx.request_repaint_of(settings_viewport_id());
            return;
        }
        self.settings = None;
        if self.setup.source == Source::Config && !self.manual_disconnect {
            self.connect();
        }
    }

    /// The bar at the top, and what its buttons do.
    fn top_bar(&mut self, ui: &mut egui::Ui, status: &Status, battery: Option<protocol::Battery>) {
        let shown = Bar {
            connected: self.connection.is_some() && !self.manual_disconnect,
            hud: self.shared.lock().unwrap().hud.visible,
            enabled: self.settings.is_none(),
            status: status_badge(status, self.manual_disconnect),
            battery: battery_badge(status, self.manual_disconnect, battery),
        };
        let (pressed, _) = bar(ui, &self.look.look.theme, &self.look.look.icons, &shown);
        match pressed {
            Some(BarAction::Connect) => self.connect(),
            Some(BarAction::Disconnect) => self.disconnect(),
            Some(BarAction::Fullscreen) => ui.ctx().send_viewport_cmd(ViewportCommand::Fullscreen(true)),
            Some(BarAction::Hud) => toggle_hud(&self.shared),
            Some(BarAction::Settings) => self.open_settings(None),
            Some(BarAction::Info) => self.info = Some(Arc::new(AtomicBool::new(false))),
            None => {}
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(window) = &self.settings else {
            return;
        };
        let action = std::mem::replace(&mut window.lock().unwrap().action, FormAction::None);
        match action {
            FormAction::Save => self.save_settings(),
            FormAction::Cancel => self.settings = None,
            FormAction::None => {}
        }
        if let Some(window) = &self.settings {
            show_settings(ctx, window, self.setup.home.clone());
        }
    }

    fn info_window(&mut self, ctx: &egui::Context) {
        let Some(closed) = &self.info else {
            return;
        };
        if closed.load(Ordering::SeqCst) {
            self.info = None;
            return;
        }
        show_info(ctx, closed, self.setup.config_dir.join("config.toml"));
    }

    /// Copies changed pixels out under the lock; converts them after.
    fn take_upload(&self) -> (Upload, [usize; 2], protocol::Rotation, Status, Option<Pointer>, Option<protocol::Battery>) {
        let mut shared = self.shared.lock().unwrap();
        let status = shared.status.clone();
        let pointer = shared.canvas.pointer;
        let battery = shared.canvas.battery;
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
        (upload, size, canvas.rotation, status, pointer, battery)
    }

    /// The F12 HUD, greyed while not connected; returns its box if shown.
    fn draw_hud(&self, ui: &egui::Ui, area: egui::Rect, status: &Status) -> Option<egui::Rect> {
        let view = {
            let shared = self.shared.lock().unwrap();
            let hud = &shared.hud;
            hud.visible.then(|| (hud_lines(hud, shared.canvas.battery, Instant::now()), hud.history.clone()))
        };
        let (lines, history) = view?;
        let dim = !matches!(status, Status::Connected) || self.manual_disconnect;
        let frame = draw_hud(ui.painter(), area, &lines, &history, dim);
        // The session line counts minutes even when nothing arrives.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        Some(frame)
    }

    fn draw_overlay(&self, ui: &egui::Ui, area: egui::Rect, hud: Option<egui::Rect>, status: &Status) {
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
        let (theme, icons) = (&self.look.look.theme, &self.look.look.icons);
        let painter = ui.painter();
        let origin = overlay_origin(area, hud);
        let icon = if overlay_warns(status) { icons.image(Icon::Warning, theme.destructive, WARNING) } else { None };
        let indent = if icon.is_some() { WARNING + 10.0 } else { 0.0 };
        let semibold = egui::FontFamily::Name("semibold".into());
        let main = painter.layout_no_wrap(main, FontId::new(14.0, semibold), theme.text);
        let detail = detail.map(|d| painter.layout_no_wrap(d, FontId::proportional(12.0), theme.icon_button.on));
        let width = indent + main.size().x.max(detail.as_ref().map_or(0.0, |d| d.size().x));
        let height = main.size().y + detail.as_ref().map_or(0.0, |d| d.size().y + 2.0);
        let bg = egui::Rect::from_min_size(origin, egui::vec2(width, height)).expand2(egui::vec2(12.0, 10.0));
        painter.rect_filled(bg, theme.radius, theme.raised);
        let main_height = main.size().y;
        if let Some(icon) = icon {
            let at = origin + egui::vec2(0.0, (main_height - WARNING) / 2.0);
            icon.paint_at(ui, egui::Rect::from_min_size(at, egui::vec2(WARNING, WARNING)));
        }
        painter.galley(origin + egui::vec2(indent, 0.0), main, theme.text);
        if let Some(detail) = detail {
            painter.galley(origin + egui::vec2(indent, main_height + 2.0), detail, theme.icon_button.on);
        }
    }
}

impl eframe::App for ViewerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // The secondary windows open: a new look must reach them too.
        let windows = [(self.settings.is_some(), settings_viewport_id()), (self.info.is_some(), info_viewport_id())];
        let open: Vec<ViewportId> = windows.into_iter().filter_map(|(open, id)| open.then_some(id)).collect();
        self.look.update(&ctx, &open);
        let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        if ctx.input(|i| i.key_pressed(Key::F11)) {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!fullscreen));
        } else if fullscreen && ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        }
        if ctx.input(|i| i.key_pressed(Key::F12)) {
            toggle_hud(&self.shared);
        }
        let (upload, size, rotation, status, pointer, battery) = self.take_upload();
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

        // Full screen shows the canvas alone: no bar.
        if !fullscreen {
            self.top_bar(ui, &status, battery);
        }
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, self.look.look.theme.container);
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
        let hud = self.draw_hud(ui, area, &status);
        self.draw_overlay(ui, area, hud, &status);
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
    fn toggle_hud_flips_visibility() {
        let shared = Mutex::new(Shared {
            canvas: Canvas::new(),
            status: Status::Connecting,
            last_error: None,
            hud: Hud::default(),
        });
        toggle_hud(&shared);
        assert!(shared.lock().unwrap().hud.visible);
        toggle_hud(&shared);
        assert!(!shared.lock().unwrap().hud.visible);
    }

    #[test]
    fn overlay_goes_below_the_hud() {
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 30.0), egui::vec2(600.0, 800.0));
        assert_eq!(overlay_origin(area, None), egui::pos2(12.0, 42.0));
        let hud = egui::Rect::from_min_max(egui::pos2(0.0, 30.0), egui::pos2(350.0, 170.0));
        assert_eq!(overlay_origin(area, Some(hud)), egui::pos2(12.0, 182.0));
    }

    #[test]
    fn draw_hud_reports_its_box() {
        let ctx = egui::Context::default();
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 30.0), egui::vec2(600.0, 800.0));
        let mut drawn = egui::Rect::NOTHING;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let lines = crate::hud::hud_lines(&Hud::default(), None, Instant::now());
            drawn = draw_hud(ui.painter(), area, &lines, &Default::default(), false);
        });
        output.textures_delta.clear();
        assert!(area.contains_rect(drawn) && drawn.height() > 60.0, "{drawn:?}");
    }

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
    fn info_fits_with_the_desktop_fonts() {
        // The last line stays above the Chiudi bar with COSMIC's usual fonts, where the system has them.
        for font in [None, Some("Open Sans"), Some("Noto Sans"), Some("DejaVu Sans"), Some("sans-serif")] {
            let theme = crate::theme::Theme { font: font.map(String::from), ..crate::theme::Theme::fallback(true) };
            let ctx = egui::Context::default();
            theme.apply(&ctx, None);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::from(INFO_SIZE));
            let file = Path::new("/home/utente/.config/kindle-screenshare/config.toml");
            let (mut button, mut last) = (egui::Rect::NOTHING, None);
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| button = info_contents(ui, file).1);
                output.textures_delta.clear();
                last = output.shapes.iter().find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text().starts_with("Impostazioni:") => {
                        Some(t.visual_bounding_rect())
                    }
                    _ => None,
                });
            }
            let last = last.expect("last line not drawn");
            // The bar holding Chiudi starts 8 points above the button.
            assert!(last.bottom() <= button.top() - 8.0, "{font:?}: last line {last:?}, button {button:?}");
        }
    }

    #[test]
    fn the_warning_shows_only_while_disconnected() {
        let now = Instant::now();
        assert!(overlay_warns(&Status::Disconnected { retry_at: now, reason: String::new() }));
        assert!(!overlay_warns(&Status::Connecting));
        assert!(!overlay_warns(&Status::Connected));
    }

    #[test]
    fn invalid_config_has_its_own_notice() {
        assert_eq!(settings_notice(false), "nessun Kindle configurato: apri le Impostazioni dal menu in alto a destra");
        assert_eq!(
            settings_notice(true),
            "impostazioni non valide: correggile nelle Impostazioni, dal menu in alto a destra"
        );
    }

    #[test]
    fn info_close_button_sits_bottom_right() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 220.0));
        let mut button = egui::Rect::NOTHING;
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| button = info_contents(ui, Path::new("/c/config.toml")).1);
            output.textures_delta.clear();
        }
        assert!(button.is_positive(), "button not laid out: {button:?}");
        assert!(screen.max.x - button.max.x <= 16.0, "Chiudi not at the right edge: {button:?}");
        assert!((8.0..=16.0).contains(&(screen.max.y - button.max.y)), "Chiudi not 8 px from the bottom: {button:?}");
    }

    #[test]
    fn info_window_repaints_on_its_own() {
        let ctx = egui::Context::default();
        let closed = Arc::new(AtomicBool::new(false));
        let id = info_viewport_id();
        let child = crate::settings::tests::child_viewport(&ctx, id, |ui| show_info(ui.ctx(), &closed, PathBuf::from("/c/config.toml")));
        assert!(child.class == egui::ViewportClass::Deferred, "info window drawn inside the main window's frame");
        crate::settings::tests::close_child(&ctx, id, &child);
        assert!(closed.load(Ordering::SeqCst));
    }

    #[test]
    fn daemon_is_looked_up_again_on_each_connect() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/unit-tmp/daemon-lookup");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let explicit = dir.join("kindle-daemon");
        let setup = AppSetup {
            source: Source::Config,
            config_dir: dir.clone(),
            known_hosts: dir.join("known_hosts"),
            daemon: Some(explicit.clone()),
            exe: dir.join("bin/kindle-screenshare"),
            cwd: dir.clone(),
            home: None,
            crop: None,
        };
        assert_eq!(setup.find_daemon(), None);
        std::fs::write(&explicit, b"x").unwrap();
        assert_eq!(setup.find_daemon(), Some(explicit));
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
