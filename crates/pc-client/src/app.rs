//! The viewer window: the Kindle screen fitted, rotated and cropped, plus a
//! status overlay while not connected.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::epaint::Vertex;
use eframe::egui::{self, Color32, ColorImage, FontId, Mesh, Shape, Stroke, TextureHandle, TextureOptions};

use crate::canvas::{Canvas, DirtyRect, Pointer};
use crate::connection::{self, Connection, Shared, Status};
use crate::layout::{Crop, place, source_to_window};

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

pub struct ViewerApp {
    shared: Arc<Mutex<Shared>>,
    crop: Option<Crop>,
    texture: Option<TextureHandle>,
    generation: u64,
    _connection: Connection,
}

impl ViewerApp {
    pub fn new(ctx: &egui::Context, command: Vec<String>, crop: Option<Crop>) -> ViewerApp {
        let shared = Arc::new(Mutex::new(Shared { canvas: Canvas::new(), status: Status::Connecting, last_error: None }));
        let repaint = ctx.clone();
        let connection = connection::spawn(command, Arc::clone(&shared), Box::new(move || repaint.request_repaint()));
        ViewerApp { shared, crop, texture: None, generation: 0, _connection: connection }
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

    fn draw_overlay(ui: &egui::Ui, status: &Status) {
        let Some((main, detail)) = status_lines(status, Instant::now()) else {
            return;
        };
        let painter = ui.painter();
        let origin = ui.max_rect().left_top() + egui::vec2(12.0, 12.0);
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

        let area = ui.max_rect();
        ui.painter().rect_filled(area, 0.0, BACKGROUND);
        let placement = place(size[0], size[1], self.crop, rotation, area);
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
        Self::draw_overlay(ui, &status);
        if matches!(status, Status::Disconnected { .. }) {
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        }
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
