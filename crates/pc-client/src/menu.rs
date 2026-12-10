//! The bar at the top of the window: Connetti or Disconnetti, full screen, the HUD, the Kindle's state and battery,
//! and the menu with the Settings and the Info.

use eframe::egui::{self, Painter, Rect, RichText, Sense, Stroke, pos2, vec2};
use protocol::Battery;

use crate::connection::Status;
use crate::icons::{Icon, Icons};
use crate::theme::Theme;
use crate::widgets;

/// At or below this charge the battery turns red.
pub const LOW_BATTERY: u8 = 15;
/// Gap between the battery's outline and its charge level.
pub const BATTERY_INSET: f32 = 2.0;

/// How the state reads: good news, or nothing to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Quiet,
}

/// Words and tone. No address here: the bar is part of the shared window.
pub fn status_badge(status: &Status, manual_disconnect: bool) -> (&'static str, Tone) {
    match (manual_disconnect, status) {
        (true, _) | (false, Status::Disconnected { .. }) => ("Disconnesso", Tone::Quiet),
        (false, Status::Connected) => ("Connesso", Tone::Good),
        (false, Status::Connecting) => ("Connessione…", Tone::Quiet),
    }
}

/// The battery right of the status: an icon and the charge, nothing about
/// charging (the user's choice).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatteryBadge {
    pub text: String,
    pub percent: u8,
    /// At or below [`LOW_BATTERY`]: the theme's red.
    pub low: bool,
}

/// Only while connected, and only once the Kindle reported a battery.
pub fn battery_badge(status: &Status, manual_disconnect: bool, battery: Option<Battery>) -> Option<BatteryBadge> {
    if manual_disconnect || !matches!(status, Status::Connected) {
        return None;
    }
    let percent = battery?.percent;
    Some(BatteryBadge { text: format!("{percent}%"), percent, low: percent <= LOW_BATTERY })
}

/// The part of `body` filled for `percent`, from the left, inside the outline.
pub fn battery_fill(body: Rect, percent: u8) -> Rect {
    let inner = body.shrink(BATTERY_INSET);
    Rect::from_min_size(inner.min, vec2(inner.width() * f32::from(percent.min(100)) / 100.0, inner.height()))
}

/// A battery drawn in `icon` (the emoji fonts are not in egui's defaults):
/// outline, terminal on the right, charge level.
pub fn paint_battery(painter: &Painter, icon: Rect, percent: u8, color: egui::Color32) {
    let terminal = vec2(2.0, icon.height() * 0.4);
    let body = Rect::from_min_max(icon.min, pos2(icon.max.x - terminal.x, icon.max.y));
    painter.rect_stroke(body, 1.5, Stroke::new(1.0, color), egui::StrokeKind::Inside);
    painter.rect_filled(Rect::from_center_size(pos2(body.max.x + terminal.x / 2.0, body.center().y), terminal), 0.5, color);
    painter.rect_filled(battery_fill(body, percent), 0.5, color);
}


/// What the bar shows.
pub struct Bar<'a> {
    /// A connection exists (connected or trying): Disconnetti; otherwise Connetti, in the accent colour.
    pub connected: bool,
    pub hud: bool,
    /// Off while the Settings are open.
    pub enabled: bool,
    pub status: (&'a str, Tone),
    pub battery: Option<BatteryBadge>,
}

/// What was pressed in the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarAction {
    Connect,
    Disconnect,
    Fullscreen,
    Hud,
    Settings,
    Info,
}

/// The bar, 48 points high, at the top of `ui`: what was pressed, and where the menu button is.
pub fn bar(ui: &mut egui::Ui, theme: &Theme, icons: &Icons, bar: &Bar) -> (Option<BarAction>, Rect) {
    let mut pressed = None;
    let mut menu = Rect::NOTHING;
    let frame = egui::Frame::new().fill(theme.background).inner_margin(egui::Margin::symmetric(8, 0));
    let on = bar.enabled;
    egui::Panel::top("barra").exact_size(48.0).resizable(false).show_separator_line(false).frame(frame).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            let (icon, label, action) = if bar.connected {
                (Icon::Disconnect, "Disconnetti", BarAction::Disconnect)
            } else {
                (Icon::Connect, "Connetti", BarAction::Connect)
            };
            if widgets::text_button(ui, theme, icons, icon, label, !bar.connected, on).clicked() {
                pressed = Some(action);
            }
            widgets::separator(ui, theme);
            let full = "Schermo intero (F11)";
            if widgets::icon_button(ui, theme, icons, Icon::Fullscreen, "Schermo intero", full, on).clicked() {
                pressed = Some(BarAction::Fullscreen);
            }
            let hud = "HUD diagnostico (F12)";
            if widgets::toggle_button(ui, theme, icons, Icon::Hud, "HUD", hud, bar.hud, on).clicked() {
                pressed = Some(BarAction::Hud);
            }
            // Right to left: the menu at the edge, then the battery, then the state, whose words give way first.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let what = "Impostazioni e informazioni";
                menu = widgets::menu_button(ui, theme, icons, Icon::Menu, "Menu", what, on, |ui| {
                    if ui.button("Impostazioni…").clicked() {
                        pressed = Some(BarAction::Settings);
                        ui.close();
                    }
                    if ui.button("Informazioni").clicked() {
                        pressed = Some(BarAction::Info);
                        ui.close();
                    }
                })
                .rect;
                if let Some(battery) = &bar.battery {
                    let colour = if battery.low { theme.destructive } else { theme.icon_button.on };
                    ui.label(RichText::new(&battery.text).size(13.0).color(colour));
                    let (icon, _) = ui.allocate_exact_size(vec2(20.0, 10.0), Sense::hover());
                    paint_battery(ui.painter(), icon, battery.percent, colour);
                    ui.add_space(4.0);
                }
                let (text, tone) = bar.status;
                let colour = match tone {
                    Tone::Good => theme.success,
                    Tone::Quiet => theme.icon_button.on,
                };
                widgets::status(ui, theme, text, colour, false);
            });
        });
    });
    (pressed, menu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::{Icon, Icons};
    use crate::theme::Theme;
    use crate::theme::tests::dir;
    use eframe::egui;
    use std::time::Instant;

    #[test]
    fn badge_for_each_status() {
        assert_eq!(status_badge(&Status::Connected, false), ("Connesso", Tone::Good));
        assert_eq!(status_badge(&Status::Connecting, false), ("Connessione…", Tone::Quiet));
        let down = Status::Disconnected { retry_at: Instant::now(), reason: "x".into() };
        assert_eq!(status_badge(&down, false), ("Disconnesso", Tone::Quiet));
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
        let expected = BatteryBadge { text: "80%".to_string(), percent: 80, low: false };
        assert_eq!(battery_badge(&Status::Connected, false, Some(HALF)), Some(expected.clone()));
        let charging = Battery { percent: 80, charging: true };
        assert_eq!(battery_badge(&Status::Connected, false, Some(charging)), Some(expected));
    }

    #[test]
    fn low_battery_is_marked_low() {
        let low = |percent, charging| {
            battery_badge(&Status::Connected, false, Some(Battery { percent, charging })).unwrap().low
        };
        assert!(low(LOW_BATTERY, false));
        assert!(low(LOW_BATTERY, true));
        assert!(!low(LOW_BATTERY + 1, false));
    }

    #[test]
    fn battery_text_renders_with_the_default_fonts() {
        // egui ships no emoji font by default: a 🔋 would be a box,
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
        assert_eq!(status_badge(&Status::Connected, true), ("Disconnesso", Tone::Quiet));
        assert_eq!(status_badge(&Status::Connecting, true), ("Disconnesso", Tone::Quiet));
    }

    /// The six icons, from a test folder: square buttons as on the desktop.
    fn icons() -> Icons {
        let root = dir("barra-icone");
        for icon in Icon::ALL {
            let file = root.join(format!("Cosmic/scalable/actions/{}-symbolic.svg", icon.name()));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let svg = r##"<svg viewBox="0 0 16 16"><path d="M0 0h16v16H0z" fill="#232323"/></svg>"##;
            std::fs::write(file, svg).unwrap();
        }
        Icons::load(&["Cosmic"], &[root])
    }

    /// The bar alone in a window `width` points wide, one frame per item of `frames` (that frame's events): the
    /// action of any frame, and where the menu button is.
    fn run(width: f32, bar: &Bar, frames: Vec<Vec<egui::Event>>) -> (Option<BarAction>, Rect) {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        let (theme, icons) = (Theme::fallback(true), icons());
        theme.apply(&ctx, None);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 300.0));
        let (mut action, mut menu) = (None, Rect::NOTHING);
        for events in frames {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                let (pressed, at) = super::bar(ui, &theme, &icons, bar);
                action = action.or(pressed);
                menu = at;
            });
            output.textures_delta.clear();
        }
        (action, menu)
    }

    fn disconnected(enabled: bool) -> Bar<'static> {
        Bar { connected: false, hud: false, enabled, status: ("Disconnesso", Tone::Quiet), battery: None }
    }

    #[test]
    fn the_bar_fits_a_narrow_window() {
        // 400 px: the menu stays inside, the status words give way first.
        let battery = Some(BatteryBadge { text: "80%".into(), percent: 80, low: false });
        let connected = Bar { connected: true, hud: true, enabled: true, status: ("Connesso", Tone::Good), battery };
        let (_, menu) = run(400.0, &connected, vec![vec![], vec![]]);
        assert!(menu.is_positive(), "menu not laid out: {menu:?}");
        assert!(menu.max.x <= 400.0, "menu outside: {menu:?}");
    }

    /// A click on Connetti, at the bar's left edge: two frames to lay out, then press and release.
    fn click_connect(enabled: bool) -> Option<BarAction> {
        let at = pos2(20.0, 24.0);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let frames = vec![vec![], vec![egui::Event::PointerMoved(at)], vec![button(true)], vec![button(false)]];
        run(600.0, &disconnected(enabled), frames).0
    }

    #[test]
    fn the_bar_is_off_while_settings_are_open() {
        // A click on Connetti with the bar off does nothing.
        assert_eq!(click_connect(false), None);
        assert_eq!(click_connect(true), Some(BarAction::Connect));
    }
}
