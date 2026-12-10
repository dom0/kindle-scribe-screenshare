//! The desktop's theme: colours, corner radius, font and icon theme. On COSMIC each file comes from the user's
//! settings, else from the system's defaults, else this program's fallback (the colours of the design study): a
//! missing or broken file does not take the others with it. On another desktop: the study's colours, light or dark,
//! with the desktop's accent.

use eframe::egui::{self, Color32, CornerRadius, Stroke, vec2};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The colours of a kind of button: at rest, under the mouse, pressed, and of its text and icon.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct States {
    pub base: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub on: Color32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// The window and the bar.
    pub background: Color32,
    pub text: Color32,
    pub divider: Color32,
    /// Around the Kindle's image.
    pub container: Color32,
    /// The status box and the menu, over the image.
    pub raised: Color32,
    pub button: States,
    pub icon_button: States,
    /// The button of the next step (Connetti).
    pub accent_button: States,
    pub accent: Color32,
    pub success: Color32,
    pub destructive: Color32,
    pub radius: f32,
    pub font: Option<String>,
    /// The icon theme's name.
    pub icons: Option<String>,
}

/// `"#RRGGBBAA"` or `"#RRGGBB"`, alpha not premultiplied.
pub fn hex(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    if !matches!(h.len(), 6 | 8) || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    let a = if h.len() == 8 { byte(6)? } else { 255 };
    Some(Color32::from_rgba_unmultiplied(byte(0)?, byte(2)?, byte(4)?, a))
}

fn colour(s: &str) -> Color32 {
    hex(s).unwrap_or(Color32::MAGENTA)
}

fn states(base: &str, hover: &str, pressed: &str, on: &str) -> States {
    States { base: colour(base), hover: colour(hover), pressed: colour(pressed), on: colour(on) }
}

// The files' shapes: only the fields this program reads; the others are ignored.
#[derive(Deserialize)]
struct Base {
    base: String,
}

#[derive(Deserialize)]
struct Container {
    base: String,
    component: Base,
    divider: String,
    on: String,
}

#[derive(Deserialize)]
struct Button {
    base: String,
    hover: String,
    pressed: String,
    on: String,
}

#[derive(Deserialize)]
struct Radii {
    radius_s: (f32, f32, f32, f32),
}

#[derive(Deserialize)]
struct Font {
    family: String,
}

/// The first of `roots` whose file `rel` reads, parses and converts.
fn read<T: DeserializeOwned, U>(roots: &[&Path], rel: &str, convert: impl Fn(T) -> Option<U>) -> Option<U> {
    roots.iter().find_map(|root| {
        let text = std::fs::read_to_string(root.join(rel)).ok()?;
        convert(ron::from_str(&text).ok()?)
    })
}

/// COSMIC's settings: the user's (`$XDG_CONFIG_HOME/cosmic`, or `~/.config/cosmic`) and the system's
/// (`/usr/share/cosmic`).
pub fn cosmic_dirs() -> (PathBuf, PathBuf) {
    let set = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let config = set("XDG_CONFIG_HOME").or_else(|| set("HOME").map(|h| h.join(".config")));
    (config.map_or_else(PathBuf::new, |c| c.join("cosmic")), PathBuf::from("/usr/share/cosmic"))
}

/// Whether `desktop` (`XDG_CURRENT_DESKTOP`, a list split on `:`) is COSMIC.
pub fn is_cosmic(desktop: Option<&str>) -> bool {
    desktop.is_some_and(|d| d.split(':').any(|name| name.eq_ignore_ascii_case("COSMIC")))
}

/// `a` moved by `t` towards `b`, channel by channel; opaque.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let c = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(c(a.r(), b.r()), c(a.g(), b.g()), c(a.b(), b.b()))
}

/// WCAG relative luminance.
fn luminance(c: Color32) -> f32 {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// The button of the next step in `accent`, mixed as COSMIC mixes it: under the mouse 20% towards a mid grey,
/// pressed half way towards the background's side; its text black or white, whichever stands out more.
pub fn accent_states(accent: Color32, dark: bool) -> States {
    let pressed = if dark { Color32::from_gray(0x14) } else { Color32::from_gray(0xBE) };
    let l = luminance(accent);
    let on = if (l + 0.05) / 0.05 >= 1.05 / (l + 0.05) { Color32::BLACK } else { Color32::WHITE };
    States { base: accent, hover: mix(accent, Color32::from_gray(0x63), 0.2), pressed: mix(accent, pressed, 0.5), on }
}

fn button(b: Button) -> Option<States> {
    Some(States { base: hex(&b.base)?, hover: hex(&b.hover)?, pressed: hex(&b.pressed)?, on: hex(&b.on)? })
}

impl Theme {
    /// The design study's colours: COSMIC's dark theme as the user has it, or COSMIC's light one.
    pub fn fallback(dark: bool) -> Theme {
        let (background, text, divider, container, raised) = if dark {
            ("#1B1B1B", "#F5F5F5", "#474747", "#272727", "#363636")
        } else {
            ("#D7D7D7", "#090909", "#AEAEAE", "#EBEBEB", "#DADADA")
        };
        let (button, icon_button, accent_button) = if dark {
            (
                states("#9E9E9E40", "#63636366", "#2B2B2B9F", "#FFFFFF"),
                states("#00000000", "#63636333", "#16161680", "#BEBEBE"),
                states("#63D0DF", "#63BAC6", "#3C737A", "#030303"),
            )
        } else {
            (
                states("#2E2E2E40", "#2B2B2B66", "#6868689F", "#000000"),
                states("#00000000", "#63636333", "#BEBEBE80", "#161616"),
                states("#00525A", "#14555C", "#5F888C", "#E1E1E1"),
            )
        };
        let (accent, success, destructive) =
            if dark { ("#63D0DF", "#5EDB8C", "#FFA09A") } else { ("#00525A", "#00572C", "#890418") };
        Theme {
            dark,
            background: colour(background),
            text: colour(text),
            divider: colour(divider),
            container: colour(container),
            raised: colour(raised),
            button,
            icon_button,
            accent_button,
            accent: colour(accent),
            success: colour(success),
            destructive: colour(destructive),
            radius: 2.0,
            font: None,
            icons: None,
        }
    }

    /// Another desktop's: the study's colours, light or dark, with `accent` if the desktop gives one; the system's
    /// sans-serif font.
    pub fn other(dark: bool, accent: Option<Color32>) -> Theme {
        let mut t = Theme::fallback(dark);
        t.font = Some("sans-serif".into());
        if let Some(accent) = accent {
            t.accent = accent;
            t.accent_button = accent_states(accent, dark);
        }
        t
    }

    /// From `user` and then `system`, both `cosmic` folders.
    pub fn load(user: &Path, system: &Path) -> Theme {
        let roots = [user, system];
        let dark = read(&roots, "com.system76.CosmicTheme.Mode/v1/is_dark", |d: bool| Some(d)).unwrap_or(true);
        let dir = if dark { "com.system76.CosmicTheme.Dark/v2" } else { "com.system76.CosmicTheme.Light/v2" };
        let file = |field: &str| format!("{dir}/{field}");
        let base = |field: &str| read(&roots, &file(field), |b: Base| hex(&b.base));
        let mut t = Theme::fallback(dark);
        if let Some((b, on, divider)) =
            read(&roots, &file("background"), |c: Container| Some((hex(&c.base)?, hex(&c.on)?, hex(&c.divider)?)))
        {
            (t.background, t.text, t.divider) = (b, on, divider);
        }
        if let Some((b, raised)) =
            read(&roots, &file("primary"), |c: Container| Some((hex(&c.base)?, hex(&c.component.base)?)))
        {
            (t.container, t.raised) = (b, raised);
        }
        t.button = read(&roots, &file("button"), button).unwrap_or(t.button);
        t.icon_button = read(&roots, &file("icon_button"), button).unwrap_or(t.icon_button);
        t.accent_button = read(&roots, &file("accent_button"), button).unwrap_or(t.accent_button);
        t.accent = base("accent").unwrap_or(t.accent);
        t.success = base("success").unwrap_or(t.success);
        t.destructive = base("destructive").unwrap_or(t.destructive);
        t.radius = read(&roots, &file("corner_radii"), |r: Radii| Some(r.radius_s.0)).unwrap_or(t.radius);
        t.font = read(&roots, &file("font"), |f: Font| Some(f.family));
        t.icons = read(&roots, &file("icon_theme"), |name: String| Some(name));
        t
    }

    pub fn egui_theme(&self) -> egui::Theme {
        if self.dark { egui::Theme::Dark } else { egui::Theme::Light }
    }

    /// The theme on `ctx`, for every window: style, fonts, and egui's dark or light no longer following the
    /// system by itself. The fonts are loaded again only if the family is not the one of `before`.
    pub fn apply(&self, ctx: &egui::Context, before: Option<&Theme>) {
        if before.is_none_or(|b| b.font != self.font) {
            ctx.set_fonts(fonts(self.font.as_deref()));
        }
        ctx.set_theme(self.egui_theme());
        ctx.set_style_of(self.egui_theme(), self.style());
    }

    /// The theme as egui's style, for every window.
    pub fn style(&self) -> egui::Style {
        let mut s = egui::Style {
            visuals: if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() },
            ..Default::default()
        };
        let r = CornerRadius::same(self.radius.round().clamp(0.0, 255.0) as u8);
        let v = &mut s.visuals;
        v.override_text_color = Some(self.text);
        v.panel_fill = self.background;
        v.window_fill = self.container;
        v.window_stroke = Stroke::new(1.0, self.divider);
        v.window_corner_radius = r;
        v.menu_corner_radius = r;
        v.faint_bg_color = self.container;
        v.extreme_bg_color = self.container;
        v.hyperlink_color = self.accent;
        v.error_fg_color = self.destructive;
        // Behind selected text the accent's dark shade, so the text stays readable; the focus outline is the accent.
        v.selection.bg_fill = self.accent_button.pressed;
        v.selection.stroke = Stroke::new(1.0, self.accent);
        v.disabled_alpha = 0.5;
        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, self.divider);
        w.noninteractive.fg_stroke = Stroke::new(1.0, self.text);
        for (wv, fill) in [
            (&mut w.inactive, self.button.base),
            (&mut w.hovered, self.button.hover),
            (&mut w.active, self.button.pressed),
            (&mut w.open, self.button.pressed),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.bg_stroke = Stroke::NONE;
            wv.fg_stroke = Stroke::new(1.0, self.button.on);
            wv.expansion = 0.0;
        }
        for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            wv.corner_radius = r;
        }
        for (style, size) in [
            (egui::TextStyle::Body, 14.0),
            (egui::TextStyle::Button, 14.0),
            (egui::TextStyle::Monospace, 14.0),
            (egui::TextStyle::Small, 12.0),
            (egui::TextStyle::Heading, 18.0),
        ] {
            if let Some(font) = s.text_styles.get_mut(&style) {
                font.size = size;
            }
        }
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        s
    }
}

/// The file of `family` in `style` (`regular`, `semibold`), as fontconfig finds it. Not `weight=400`: for
/// fontconfig that is not the regular weight.
fn font_file(family: &str, style: &str) -> Option<Vec<u8>> {
    let out =
        std::process::Command::new("fc-match").args(["-f", "%{file}", &format!("{family}:{style}")]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8(out.stdout).ok()?;
    std::fs::read(path.trim()).ok().filter(|b| is_font(b))
}

/// A TrueType or OpenType file, or a collection of them: what egui can read. It stops at start on anything else
/// fontconfig may answer (bitmap or Type 1 fonts).
fn is_font(bytes: &[u8]) -> bool {
    bytes.get(..4).is_some_and(|tag| [&[0, 1, 0, 0][..], b"OTTO", b"true", b"ttcf"].contains(&tag))
}

/// egui's fonts with `family` in front. The family `"semibold"`, for the buttons with words, is always there: the
/// family's semibold, else its regular, else egui's own font.
pub fn fonts(family: Option<&str>) -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    let proportional = egui::FontFamily::Proportional;
    let mut semibold = defs.families.get(&proportional).cloned().unwrap_or_default();
    if let Some(family) = family
        && let Some(regular) = font_file(family, "regular")
    {
        defs.font_data.insert("cosmic".into(), Arc::new(egui::FontData::from_owned(regular)));
        defs.families.entry(proportional).or_default().insert(0, "cosmic".into());
        semibold.insert(0, "cosmic".into());
        if let Some(bold) = font_file(family, "semibold") {
            defs.font_data.insert("cosmic-semibold".into(), Arc::new(egui::FontData::from_owned(bold)));
            semibold.insert(0, "cosmic-semibold".into());
        }
    }
    defs.families.insert(egui::FontFamily::Name("semibold".into()), semibold);
    defs
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    pub(crate) fn dir(name: &str) -> PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/unit-tmp").join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Writes `text` as the file `field` of the dark or light theme under `root`, a `cosmic` folder.
    pub(crate) fn put(root: &Path, dark: bool, field: &str, text: &str) {
        let name = if dark { "Dark" } else { "Light" };
        let d = root.join(format!("com.system76.CosmicTheme.{name}/v2"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(field), text).unwrap();
    }

    pub(crate) fn mode(root: &Path, dark: bool) {
        let d = root.join("com.system76.CosmicTheme.Mode/v1");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("is_dark"), dark.to_string()).unwrap();
    }

    /// A container file as COSMIC writes it, with fields this program does not read.
    pub(crate) fn container(base: &str) -> String {
        format!(
            r##"(
    base: "{base}",
    component: (
        base: "#2E2E2EFF",
        hover: "#434343FF",
        selected_text: "#63D0DFFF",
        on: "#FFFFFFFF",
    ),
    divider: "#474747FF",
    on: "#F5F5F5FF",
    small_widget: "#27272740",
)"##
        )
    }

    pub(crate) const ACCENT: &str = r##"(
    base: "#112233FF",
    hover: "#63BAC6FF",
    pressed: "#3C737AFF",
    on: "#000000FF",
    disabled_border: "#63D0DF80",
)"##;

    const FONT: &str = r#"(
    family: "Open Sans",
    weight: Normal,
    stretch: Normal,
    style: Normal,
)"#;

    const RADII: &str = r#"(
    radius_0: (0.0, 0.0, 0.0, 0.0),
    radius_xs: (2.0, 2.0, 2.0, 2.0),
    radius_s: (4.0, 4.0, 4.0, 4.0),
    radius_m: (8.0, 8.0, 8.0, 8.0),
)"#;

    pub(crate) fn grey(v: u8) -> Color32 {
        Color32::from_rgb(v, v, v)
    }

    #[test]
    fn hex_colours() {
        assert_eq!(hex("#63D0DFFF"), Some(Color32::from_rgb(0x63, 0xD0, 0xDF)));
        let half = hex("#9E9E9E40").unwrap();
        assert_eq!(half, Color32::from_rgba_unmultiplied(0x9E, 0x9E, 0x9E, 0x40));
        assert_eq!(half.a(), 0x40);
        assert_eq!(hex("#1B1B1B"), Some(grey(0x1B)));
        assert_eq!(hex("rosso"), None);
        assert_eq!(hex("#12"), None);
        assert_eq!(hex("#12345G"), None);
    }

    #[test]
    fn the_user_theme_wins() {
        let (user, system) = (dir("tema-vince/utente"), dir("tema-vince/sistema"));
        put(&user, true, "background", &container("#101010FF"));
        put(&system, true, "background", &container("#202020FF"));
        put(&user, true, "accent", ACCENT);
        put(&user, true, "font", FONT);
        put(&user, true, "corner_radii", RADII);
        put(&user, true, "icon_theme", r#""Cosmic""#);
        let t = Theme::load(&user, &system);
        assert!(t.dark, "senza is_dark: scuro");
        assert_eq!(t.background, grey(0x10));
        assert_eq!(t.text, Color32::from_rgb(0xF5, 0xF5, 0xF5));
        assert_eq!(t.accent, Color32::from_rgb(0x11, 0x22, 0x33));
        assert_eq!(t.font.as_deref(), Some("Open Sans"));
        assert_eq!(t.radius, 4.0);
        assert_eq!(t.icons.as_deref(), Some("Cosmic"));
    }

    #[test]
    fn a_missing_or_broken_file_falls_back_alone() {
        let (user, system) = (dir("tema-rotto/utente"), dir("tema-rotto/sistema"));
        put(&user, true, "primary", "(base: ");
        put(&system, true, "primary", &container("#303030FF"));
        put(&user, true, "background", &container("#101010FF"));
        put(&user, true, "success", r#"(base: "verde")"#);
        let t = Theme::load(&user, &system);
        assert_eq!(t.container, grey(0x30), "primary rotto: quello di sistema");
        assert_eq!(t.raised, grey(0x2E));
        assert_eq!(t.background, grey(0x10), "gli altri file si leggono lo stesso");
        let fallback = Theme::fallback(true);
        assert_eq!(t.accent, fallback.accent, "accent da nessuna parte");
        assert_eq!(t.success, fallback.success, "un colore che non è un colore");
    }

    #[test]
    fn light_when_cosmic_says_so() {
        let (user, system) = (dir("tema-chiaro/utente"), dir("tema-chiaro/sistema"));
        mode(&system, false);
        put(&user, false, "background", &container("#E0E0E0FF"));
        put(&user, true, "background", &container("#101010FF"));
        let t = Theme::load(&user, &system);
        assert!(!t.dark);
        assert_eq!(t.background, grey(0xE0));
        assert_eq!(t.accent, Theme::fallback(false).accent);
        assert_eq!(t.egui_theme(), egui::Theme::Light);
        mode(&user, true);
        assert!(Theme::load(&user, &system).dark, "is_dark dell'utente prima di quello di sistema");
        let empty = dir("tema-vuoto");
        assert_eq!(Theme::load(&empty, &empty), Theme::fallback(true));
    }

    #[test]
    fn fallbacks_are_the_study_colours() {
        let dark = Theme::fallback(true);
        assert_eq!(dark.background, grey(0x1B));
        assert_eq!(dark.accent, Color32::from_rgb(0x63, 0xD0, 0xDF));
        assert_eq!(dark.raised, grey(0x36));
        assert_eq!(dark.radius, 2.0);
        assert_eq!((dark.font.as_deref(), dark.icons.as_deref()), (None, None));
        let light = Theme::fallback(false);
        assert_eq!(light.background, grey(0xD7));
        assert_eq!(light.accent, Color32::from_rgb(0x00, 0x52, 0x5A));
    }

    #[test]
    fn the_accent_states_are_cosmics() {
        let near = |a: Color32, b: Color32| a.to_array().iter().zip(b.to_array()).all(|(x, y)| x.abs_diff(y) <= 2);
        for dark in [true, false] {
            let f = Theme::fallback(dark);
            let s = accent_states(f.accent, dark);
            for (got, want) in
                [(s.base, f.accent_button.base), (s.hover, f.accent_button.hover), (s.pressed, f.accent_button.pressed)]
            {
                assert!(near(got, want), "{dark}: {got:?} invece di {want:?}");
            }
        }
        assert_eq!(accent_states(hex("#63D0DF").unwrap(), true).on, Color32::BLACK);
        assert_eq!(accent_states(hex("#00525A").unwrap(), false).on, Color32::WHITE);
    }

    #[test]
    fn another_desktop_gets_the_study_colours_with_its_accent() {
        let blue = hex("#3584E4").unwrap();
        let t = Theme::other(false, Some(blue));
        assert!(!t.dark);
        assert_eq!(t.background, Theme::fallback(false).background);
        assert_eq!((t.accent, t.accent_button.base), (blue, blue));
        assert_eq!(t.accent_button, accent_states(blue, false));
        assert_eq!((t.font.as_deref(), t.icons.as_deref()), (Some("sans-serif"), None));
        let (plain, study) = (Theme::other(true, None), Theme::fallback(true));
        assert_eq!((plain.accent, plain.accent_button), (study.accent, study.accent_button));
    }

    #[test]
    fn cosmic_is_named_by_the_desktop() {
        for yes in ["COSMIC", "cosmic", "pop:COSMIC"] {
            assert!(is_cosmic(Some(yes)), "{yes}");
        }
        for no in ["GNOME", "KDE", "", "COSMICA", "ubuntu:GNOME"] {
            assert!(!is_cosmic(Some(no)), "{no}");
        }
        assert!(!is_cosmic(None));
    }

    #[test]
    fn only_truetype_and_opentype_fonts() {
        for good in [&[0u8, 1, 0, 0, 9][..], b"OTTO....", b"true....", b"ttcf...."] {
            assert!(is_font(good), "{good:?}");
        }
        for bad in [&b"STARTFONT 2.1"[..], &[0x1f, 0x8b, 8, 0], b"%!PS-AdobeFont", b"", b"OTT"] {
            assert!(!is_font(bad), "{bad:?}");
        }
    }

    #[test]
    fn semibold_always_exists() {
        let defs = fonts(None);
        let proportional = &defs.families[&egui::FontFamily::Proportional];
        assert_eq!(&defs.families[&egui::FontFamily::Name("semibold".into())], proportional);
    }

    #[test]
    fn the_style_uses_the_theme() {
        let t = Theme::fallback(true);
        let s = t.style();
        let v = &s.visuals;
        assert!(v.dark_mode);
        assert_eq!(v.panel_fill, t.background);
        assert_eq!(v.widgets.inactive.weak_bg_fill, t.button.base);
        assert_eq!(v.widgets.hovered.weak_bg_fill, t.button.hover);
        assert_eq!(v.widgets.active.weak_bg_fill, t.button.pressed);
        assert_eq!(v.widgets.inactive.fg_stroke.color, t.button.on);
        assert_eq!(v.widgets.inactive.corner_radius, CornerRadius::same(2));
        assert_eq!(v.selection.stroke.color, t.accent);
        assert_eq!(v.override_text_color, Some(t.text));
        assert_eq!(v.disabled_alpha, 0.5);
        assert_eq!(s.spacing.interact_size.y, 32.0);
        assert_eq!(t.egui_theme(), egui::Theme::Dark);
        assert!(!Theme::fallback(false).style().visuals.dark_mode);
    }
}
