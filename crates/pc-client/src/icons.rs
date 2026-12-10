//! The symbolic icons, from COSMIC's icon theme or else Adwaita's, made white to be tinted with the theme's colours.

use eframe::egui::{self, Color32, vec2};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Icon {
    Connect,
    Disconnect,
    Fullscreen,
    Hud,
    Menu,
    Warning,
}

impl Icon {
    pub const ALL: [Icon; 6] = [Icon::Connect, Icon::Disconnect, Icon::Fullscreen, Icon::Hud, Icon::Menu, Icon::Warning];

    /// Its name in an icon theme, without `-symbolic.svg`.
    pub fn name(self) -> &'static str {
        match self {
            Icon::Connect => "media-playback-start",
            Icon::Disconnect => "media-playback-stop",
            Icon::Fullscreen => "view-fullscreen",
            Icon::Hud => "utilities-system-monitor",
            Icon::Menu => "open-menu",
            Icon::Warning => "dialog-warning",
        }
    }
}

/// Every `fill="…"` but `none` becomes white: a tint then gives the icon the theme's colour.
pub fn whiten(svg: &str) -> String {
    const FILL: &str = "fill=\"";
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while let Some(i) = rest.find(FILL) {
        let (head, tail) = rest.split_at(i + FILL.len());
        out.push_str(head);
        let end = tail.find('"').unwrap_or(tail.len());
        out.push_str(if &tail[..end] == "none" { "none" } else { "#FFFFFF" });
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// The icons found, each with its address for egui's image cache; a missing one leaves its button with words.
#[derive(Clone, Default)]
pub struct Icons {
    svgs: BTreeMap<Icon, (String, Arc<[u8]>)>,
}

/// The context folders (`actions`, `ui`, …) of an icon theme, in its `scalable` and `symbolic` folders.
fn contexts(theme: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = ["scalable", "symbolic"]
        .iter()
        .filter_map(|kind| std::fs::read_dir(theme.join(kind)).ok())
        .flat_map(|entries| entries.filter_map(|e| e.ok().map(|e| e.path())))
        .filter(|p| p.is_dir())
        .collect();
    found.sort();
    found
}

impl Icons {
    /// Each icon from the first of `themes` that has it, in any of `roots`, in any context folder. The address
    /// carries the theme's name: with another theme egui does not show the old picture it keeps.
    pub fn load(themes: &[&str], roots: &[PathBuf]) -> Icons {
        let folders: Vec<(&str, Vec<PathBuf>)> =
            themes.iter().map(|&t| (t, roots.iter().flat_map(|r| contexts(&r.join(t))).collect())).collect();
        let svgs = Icon::ALL
            .into_iter()
            .filter_map(|icon| {
                folders.iter().find_map(|(theme, dirs)| {
                    dirs.iter().find_map(|d| {
                        let svg = std::fs::read_to_string(d.join(format!("{}-symbolic.svg", icon.name()))).ok()?;
                        let uri = format!("bytes://icona/{theme}/{}.svg", icon.name());
                        Some((icon, (uri, Arc::from(whiten(&svg).into_bytes()))))
                    })
                })
            })
            .collect();
        Icons { svgs }
    }

    /// From `~/.local/share/icons` and `/usr/share/icons`: the theme `named`, then Cosmic, then Adwaita.
    pub fn system(named: Option<&str>) -> Icons {
        let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
        let roots: Vec<PathBuf> =
            home.map(|h| h.join(".local/share/icons")).into_iter().chain([PathBuf::from("/usr/share/icons")]).collect();
        let mut themes: Vec<&str> = named.into_iter().collect();
        for t in ["Cosmic", "Adwaita"] {
            if !themes.contains(&t) {
                themes.push(t);
            }
        }
        Icons::load(&themes, &roots)
    }

    pub fn has(&self, icon: Icon) -> bool {
        self.svgs.contains_key(&icon)
    }

    /// Where egui keeps its picture: `bytes://icona/<theme>/<name>.svg`.
    pub fn uri(&self, icon: Icon) -> Option<&str> {
        self.svgs.get(&icon).map(|(uri, _)| uri.as_str())
    }

    /// The icon `size` points wide and high, in `tint`.
    pub fn image(&self, icon: Icon, tint: Color32, size: f32) -> Option<egui::Image<'static>> {
        let (uri, svg) = self.svgs.get(&icon)?;
        Some(
            egui::Image::from_bytes(uri.clone(), egui::load::Bytes::Shared(Arc::clone(svg)))
                .tint(tint)
                .fit_to_exact_size(vec2(size, size)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn whiten_makes_fills_white() {
        let svg = r##"<path d="M0 0" fill="#232323"/><rect fill="white"/><g fill="none"/><path fill="#808080" fill-opacity="0.00"/>"##;
        assert_eq!(
            whiten(svg),
            r##"<path d="M0 0" fill="#FFFFFF"/><rect fill="#FFFFFF"/><g fill="none"/><path fill="#FFFFFF" fill-opacity="0.00"/>"##
        );
    }

    /// A clean folder under `target/unit-tmp`.
    fn dir(name: &str) -> PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/unit-tmp").join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The icon `<rel>-symbolic.svg` under `root`, coloured like Adwaita's.
    fn svg(root: &Path, rel: &str) {
        let file = root.join(format!("{rel}-symbolic.svg"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, r##"<svg><path fill="#2e3436"/></svg>"##).unwrap();
    }

    #[test]
    fn icons_come_from_the_theme_folder() {
        let root = dir("icone");
        svg(&root, "Cosmic/scalable/actions/media-playback-start");
        let icons = Icons::load(&["Cosmic"], std::slice::from_ref(&root));
        assert!(icons.has(Icon::Connect));
        assert!(!icons.has(Icon::Disconnect));
        assert!(!Icons::load(&["Altro"], &[root]).has(Icon::Connect), "un tema senza cartella");
        assert!(!Icons::default().has(Icon::Connect));
        assert_eq!(Icon::Connect.name(), "media-playback-start");
        assert_eq!(Icon::Hud.name(), "utilities-system-monitor");
    }

    #[test]
    fn adwaita_fills_in_by_name_in_any_context() {
        // first: Adwaita; second: Cosmic. The themes' order wins over the folders' order.
        let (first, second) = (dir("icone-adwaita/a"), dir("icone-adwaita/b"));
        svg(&second, "Cosmic/scalable/actions/media-playback-start");
        svg(&first, "Adwaita/symbolic/actions/media-playback-start");
        svg(&first, "Adwaita/symbolic/ui/open-menu");
        let icons = Icons::load(&["Cosmic", "Adwaita"], &[first, second]);
        assert!(icons.has(Icon::Connect) && icons.has(Icon::Menu));
        assert!(!icons.has(Icon::Hud));
        assert_eq!(icons.uri(Icon::Connect), Some("bytes://icona/Cosmic/media-playback-start.svg"));
        assert_eq!(icons.uri(Icon::Menu), Some("bytes://icona/Adwaita/open-menu.svg"));
    }
}
