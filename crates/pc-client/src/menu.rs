//! The status shown at the right of the menu bar.

use eframe::egui::{Color32, Painter, Rect, Stroke, pos2, vec2};
use protocol::Battery;

use crate::connection::Status;

pub const GREEN: Color32 = Color32::from_rgb(0x2E, 0x7D, 0x32);
pub const YELLOW: Color32 = Color32::from_rgb(0xF9, 0xA8, 0x25);
pub const GREY: Color32 = Color32::from_rgb(0x9E, 0x9E, 0x9E);
pub const RED: Color32 = Color32::from_rgb(0xC6, 0x28, 0x28);
/// At or below this charge the battery turns red.
pub const LOW_BATTERY: u8 = 15;
/// Gap between the battery's outline and its charge level.
pub const BATTERY_INSET: f32 = 2.0;

/// Text and dot colour. No address here: the bar is part of the shared window.
pub fn status_badge(status: &Status, manual_disconnect: bool) -> (&'static str, Color32) {
    match (manual_disconnect, status) {
        (true, _) | (false, Status::Disconnected { .. }) => ("Disconnesso", GREY),
        (false, Status::Connected) => ("Connesso", GREEN),
        (false, Status::Connecting) => ("Connessione…", YELLOW),
    }
}

/// The battery right of the status: an icon and the charge, nothing about
/// charging (the user's choice).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatteryBadge {
    pub text: String,
    pub percent: u8,
    /// Red when low; `None`: the theme's text colour.
    pub color: Option<Color32>,
}

/// Only while connected, and only once the Kindle reported a battery.
pub fn battery_badge(status: &Status, manual_disconnect: bool, battery: Option<Battery>) -> Option<BatteryBadge> {
    if manual_disconnect || !matches!(status, Status::Connected) {
        return None;
    }
    let percent = battery?.percent;
    Some(BatteryBadge { text: format!("{percent}%"), percent, color: (percent <= LOW_BATTERY).then_some(RED) })
}

/// The part of `body` filled for `percent`, from the left, inside the outline.
pub fn battery_fill(body: Rect, percent: u8) -> Rect {
    let inner = body.shrink(BATTERY_INSET);
    Rect::from_min_size(inner.min, vec2(inner.width() * f32::from(percent.min(100)) / 100.0, inner.height()))
}

/// A battery drawn in `icon` (the emoji fonts are not in egui's defaults):
/// outline, terminal on the right, charge level.
pub fn paint_battery(painter: &Painter, icon: Rect, percent: u8, color: Color32) {
    let terminal = vec2(2.0, icon.height() * 0.4);
    let body = Rect::from_min_max(icon.min, pos2(icon.max.x - terminal.x, icon.max.y));
    painter.rect_stroke(body, 1.5, Stroke::new(1.0, color), eframe::egui::StrokeKind::Inside);
    painter.rect_filled(Rect::from_center_size(pos2(body.max.x + terminal.x / 2.0, body.center().y), terminal), 0.5, color);
    painter.rect_filled(battery_fill(body, percent), 0.5, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn badge_for_each_status() {
        assert_eq!(status_badge(&Status::Connected, false), ("Connesso", GREEN));
        assert_eq!(status_badge(&Status::Connecting, false), ("Connessione…", YELLOW));
        let down = Status::Disconnected { retry_at: Instant::now(), reason: "x".into() };
        assert_eq!(status_badge(&down, false), ("Disconnesso", GREY));
    }

    const HALF: Battery = Battery { percent: 80, charging: false };

    #[test]
    fn battery_badge_only_when_connected() {
        let down = Status::Disconnected { retry_at: Instant::now(), reason: "x".into() };
        assert_eq!(battery_badge(&Status::Connecting, false, Some(HALF)), None);
        assert_eq!(battery_badge(&down, false, Some(HALF)), None);
        assert_eq!(battery_badge(&Status::Connected, true, Some(HALF)), None);
        assert_eq!(battery_badge(&Status::Connected, false, None), None);
        assert!(battery_badge(&Status::Connected, false, Some(HALF)).is_some());
    }

    #[test]
    fn battery_badge_shows_only_the_percentage() {
        let expected = BatteryBadge { text: "80%".to_string(), percent: 80, color: None };
        assert_eq!(battery_badge(&Status::Connected, false, Some(HALF)), Some(expected.clone()));
        let charging = Battery { percent: 80, charging: true };
        assert_eq!(battery_badge(&Status::Connected, false, Some(charging)), Some(expected));
    }

    #[test]
    fn low_battery_is_red() {
        let color = |percent, charging| {
            battery_badge(&Status::Connected, false, Some(Battery { percent, charging })).and_then(|b| b.color)
        };
        assert_eq!(color(LOW_BATTERY, false), Some(RED));
        assert_eq!(color(LOW_BATTERY, true), Some(RED));
        assert_eq!(color(LOW_BATTERY + 1, false), None);
    }

    #[test]
    fn battery_text_renders_with_the_default_fonts() {
        // egui 0.37 ships no emoji font by default: a 🔋 would be a box,
        // which is why the icon is drawn.
        let ctx = eframe::egui::Context::default();
        let mut output = ctx.run_ui(eframe::egui::RawInput::default(), |_| {});
        output.textures_delta.clear();
        let font = eframe::egui::FontId::proportional(14.0);
        let text = battery_badge(&Status::Connected, false, Some(HALF)).unwrap().text;
        assert!(ctx.fonts_mut(|f| f.has_glyphs(&font, &text)), "{text:?} would render with boxes");
    }

    #[test]
    fn battery_fill_follows_the_charge() {
        let body = Rect::from_min_size(pos2(0.0, 0.0), vec2(20.0, 10.0));
        let inner = body.shrink(BATTERY_INSET);
        assert_eq!(battery_fill(body, 100), inner);
        let half = battery_fill(body, 50);
        assert_eq!((half.left(), half.top(), half.bottom()), (inner.left(), inner.top(), inner.bottom()));
        assert_eq!(half.width(), inner.width() / 2.0);
        assert_eq!(battery_fill(body, 0).width(), 0.0);
    }

    #[test]
    fn manual_disconnect_shows_disconnected() {
        assert_eq!(status_badge(&Status::Connected, true), ("Disconnesso", GREY));
        assert_eq!(status_badge(&Status::Connecting, true), ("Disconnesso", GREY));
    }
}
