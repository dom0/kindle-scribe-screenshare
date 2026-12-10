//! The few pieces drawn by hand in COSMIC's style: buttons with an icon, with words, in the accent colour, on or
//! off, the bar's separator and the Kindle's state.

use crate::icons::{Icon, Icons};
use crate::theme::{States, Theme};
use eframe::egui::{self, Color32, Response, RichText, Sense, Stroke, Ui, vec2};

/// The height of a button.
pub const HEIGHT: f32 = 32.0;
const ICON: f32 = 16.0;

/// `add` with the widgets' colours at rest, under the mouse and pressed set to `states`.
fn with_states<R>(ui: &mut Ui, states: States, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (wv, fill) in
            [(&mut w.inactive, states.base), (&mut w.hovered, states.hover), (&mut w.active, states.pressed)]
        {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.bg_stroke = Stroke::NONE;
            wv.fg_stroke = Stroke::new(1.0, states.on);
        }
        add(ui)
    })
    .inner
}

/// A square button with `icon`, or with `label` where the icon is missing; `hover` says what it does.
pub fn icon_button(
    ui: &mut Ui,
    theme: &Theme,
    icons: &Icons,
    icon: Icon,
    label: &str,
    hover: &str,
    enabled: bool,
) -> Response {
    let states = theme.icon_button;
    with_states(ui, states, |ui| {
        let button = match icons.image(icon, states.on, ICON) {
            Some(image) => egui::Button::image(image).min_size(vec2(HEIGHT, HEIGHT)),
            None => egui::Button::new(RichText::new(label).color(states.on)).min_size(vec2(0.0, HEIGHT)),
        };
        ui.add_enabled(enabled, button)
    })
    .on_hover_text(hover)
    .on_disabled_hover_text(hover)
}

/// A button with `icon` and `label` in semibold; `accent`: the button of the next step.
pub fn text_button(
    ui: &mut Ui,
    theme: &Theme,
    icons: &Icons,
    icon: Icon,
    label: &str,
    accent: bool,
    enabled: bool,
) -> Response {
    let states = if accent { theme.accent_button } else { theme.button };
    with_states(ui, states, |ui| {
        let text = RichText::new(label).color(states.on).family(egui::FontFamily::Name("semibold".into()));
        let button = match icons.image(icon, states.on, ICON) {
            Some(image) => egui::Button::image_and_text(image, text),
            None => egui::Button::new(text),
        };
        ui.add_enabled(enabled, button.min_size(vec2(0.0, HEIGHT)))
    })
}

/// The colours of a button that stays pressed while `on`: an icon button's when off, a plain button's when on.
fn toggle_states(theme: &Theme, on: bool) -> States {
    if on { theme.button } else { theme.icon_button }
}

/// A square button with `icon` (or `label`) that shows whether its thing is `on`, like the HUD's.
#[allow(clippy::too_many_arguments)]
pub fn toggle_button(
    ui: &mut Ui,
    theme: &Theme,
    icons: &Icons,
    icon: Icon,
    label: &str,
    hover: &str,
    on: bool,
    enabled: bool,
) -> Response {
    let states = toggle_states(theme, on);
    with_states(ui, states, |ui| {
        let button = match icons.image(icon, states.on, ICON) {
            Some(image) => egui::Button::image(image).min_size(vec2(HEIGHT, HEIGHT)),
            None => egui::Button::new(RichText::new(label).color(states.on)).min_size(vec2(0.0, HEIGHT)),
        };
        ui.add_enabled(enabled, button)
    })
    .on_hover_text(hover)
    .on_disabled_hover_text(hover)
}

/// A square button with `icon` (or `label`) that opens a menu of `content` below it; `hover` says what is in it.
#[allow(clippy::too_many_arguments)]
pub fn menu_button(
    ui: &mut Ui,
    theme: &Theme,
    icons: &Icons,
    icon: Icon,
    label: &str,
    hover: &str,
    enabled: bool,
    content: impl FnOnce(&mut Ui),
) -> Response {
    let states = theme.icon_button;
    ui.add_enabled_ui(enabled, |ui| {
        with_states(ui, states, |ui| {
            let button = match icons.image(icon, states.on, ICON) {
                Some(image) => egui::Button::image(image).min_size(vec2(HEIGHT, HEIGHT)),
                None => egui::Button::new(RichText::new(label).color(states.on)).min_size(vec2(0.0, HEIGHT)),
            };
            egui::containers::menu::MenuButton::from_button(button).ui(ui, content).0
        })
    })
    .inner
    .on_hover_text(hover)
    .on_disabled_hover_text(hover)
}

/// A short upright line between groups of buttons.
pub fn separator(ui: &mut Ui, theme: &Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme.divider);
}

/// A round dot of `colour`.
pub fn dot(ui: &mut Ui, colour: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, colour);
    response
}

/// The Kindle's state in a right-to-left row: its words if they fit, the dot of `colour` before them. `bad`: the
/// words take the colour too.
pub fn status(ui: &mut Ui, theme: &Theme, text: &str, colour: Color32, bad: bool) {
    let words = if bad { colour } else { theme.icon_button.on };
    let galley = egui::WidgetText::from(RichText::new(text).size(13.0).color(words)).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Body,
    );
    let spacing = ui.spacing().item_spacing.x;
    let fits = ui.available_width() >= galley.size().x + 8.0 + 3.0 * spacing;
    if fits {
        ui.label(galley);
    }
    let dot = dot(ui, colour);
    if !fits {
        dot.on_hover_text(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toggle_on_is_filled_like_a_button() {
        // Off: the icon buttons' colours; on: the plain buttons' (grey fill), like the mockup's HUD.
        let theme = Theme::fallback(true);
        assert_eq!(toggle_states(&theme, false), theme.icon_button);
        assert_eq!(toggle_states(&theme, true), theme.button);
    }
}
