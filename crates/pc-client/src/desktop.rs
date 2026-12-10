//! The desktop's look, followed while the window is open: on COSMIC from its theme files, elsewhere from the
//! desktop portal.

use crate::icons::Icons;
use crate::theme::{Theme, cosmic_dirs, is_cosmic};
use eframe::egui::{self, Color32};
use notify::event::{EventKind, ModifyKind, RenameMode};
use notify::{RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use zbus::zvariant::{OwnedValue, Value};

/// What the window looks like: the theme, and the icons of its icon theme.
#[derive(Clone)]
pub struct Look {
    pub theme: Theme,
    pub icons: Icons,
}

/// The look in use, and where the next ones come from.
pub struct Current {
    pub look: Look,
    looks: Option<Receiver<Look>>,
}

impl Current {
    /// `look` applied to `ctx` now; the next ones come from `looks`, if the desktop is followed.
    pub fn new(ctx: &egui::Context, look: Look, looks: Option<Receiver<Look>>) -> Current {
        look.theme.apply(ctx, None);
        Current { look, looks }
    }

    /// Takes the last look arrived and applies it; `others`, the secondary windows open, are drawn again too, as
    /// nothing else wakes them. Whether a new look came.
    pub fn update(&mut self, ctx: &egui::Context, others: &[egui::ViewportId]) -> bool {
        let Some(look) = self.looks.as_ref().and_then(|l| l.try_iter().last()) else {
            return false;
        };
        look.theme.apply(ctx, Some(&self.look.theme));
        self.look = look;
        for &id in others {
            ctx.request_repaint_of(id);
        }
        true
    }
}

/// The desktop's look now, and its new looks as they come; `ctx` is woken for each. On COSMIC (`desktop`, from
/// `XDG_CURRENT_DESKTOP`) from its theme files; elsewhere from the desktop portal, waited for at most
/// [`PORTAL_WAIT`]: until it answers, the study's dark colours.
pub fn start(ctx: egui::Context, desktop: Option<&str>) -> (Look, Receiver<Look>) {
    let (tx, rx) = mpsc::channel();
    let wake = waker(ctx);
    if is_cosmic(desktop) {
        let (user, system) = cosmic_dirs();
        let theme = Theme::load(&user, &system);
        let first = Look { icons: Icons::system(theme.icons.as_deref()), theme };
        // Without the user's folder there is nothing to follow.
        let _ = follow_cosmic(user, system, first.clone(), tx, wake);
        return (first, rx);
    }
    let icons = Icons::system(None);
    let fallback = Look { theme: Theme::other(true, None), icons: icons.clone() };
    // Without a thread the sender is gone, and the fallback comes at once.
    let _ = std::thread::Builder::new().name("tema-portale".into()).spawn(move || {
        let Ok(portal) = Portal::connect() else {
            return;
        };
        let Ok(changes) = portal.changes() else {
            return;
        };
        follow_portal(|key| portal.read(key), changes, icons, tx, wake);
    });
    (first_look(&rx, PORTAL_WAIT, fallback), rx)
}

/// Wakes the main window, which applies a new look: by name, since a bare repaint would go to the settings window
/// if it were drawing a frame just then.
fn waker(ctx: egui::Context) -> impl Fn() + Send + 'static {
    move || ctx.request_repaint_of(egui::ViewportId::ROOT)
}

/// How long the window waits for the portal at start.
const PORTAL_WAIT: Duration = Duration::from_millis(500);

/// The first look from `looks`, waited for at most `wait`; `fallback` if none comes, at once if nobody can send one.
fn first_look(looks: &Receiver<Look>, wait: Duration, fallback: Look) -> Look {
    looks.recv_timeout(wait).unwrap_or(fallback)
}

/// The portal's namespace for light or dark and the accent.
const APPEARANCE: &str = "org.freedesktop.appearance";

/// The portal's `color-scheme`: dark (`1`) or light (`0`, no preference, and `2`); another value says nothing.
/// `Read`, on old portals, wraps the value in one more variant.
fn scheme(v: &Value) -> Option<bool> {
    match v {
        Value::Value(inner) => scheme(inner),
        Value::U32(1) => Some(true),
        Value::U32(0 | 2) => Some(false),
        _ => None,
    }
}

/// The portal's `accent-color`: three numbers from 0 to 1; anything else is no accent.
fn accent(v: &Value) -> Option<Color32> {
    match v {
        Value::Value(inner) => accent(inner),
        Value::Structure(s) => {
            let channel = |f: &Value| match f {
                Value::F64(x) if (0.0..=1.0).contains(x) => Some((x * 255.0).round() as u8),
                _ => None,
            };
            match s.fields() {
                [r, g, b] => Some(Color32::from_rgb(channel(r)?, channel(g)?, channel(b)?)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Follows the desktop portal: `read` gives a key of [`APPEARANCE`], `changes` the portal's `SettingChanged`
/// signals, subscribed to before reading. The first look goes to `looks` at once, then a new one for each change
/// that makes another theme; `wake` after each. A portal that answers neither key is no portal: nothing is sent.
fn follow_portal(
    read: impl Fn(&str) -> Option<OwnedValue>,
    changes: impl Iterator<Item = (String, String, OwnedValue)>,
    icons: Icons,
    looks: Sender<Look>,
    wake: impl Fn(),
) {
    let (s, a) = (read("color-scheme"), read("accent-color"));
    if s.is_none() && a.is_none() {
        return;
    }
    let mut dark = s.as_deref().and_then(scheme).unwrap_or(false);
    let mut colour = a.as_deref().and_then(accent);
    let mut last = Theme::other(dark, colour);
    if looks.send(Look { theme: last.clone(), icons: icons.clone() }).is_err() {
        return;
    }
    wake();
    for (namespace, key, value) in changes {
        if namespace != APPEARANCE {
            continue;
        }
        match key.as_str() {
            "color-scheme" => dark = scheme(&value).unwrap_or(dark),
            "accent-color" => colour = accent(&value),
            _ => continue,
        }
        let theme = Theme::other(dark, colour);
        if theme == last {
            continue;
        }
        last = theme.clone();
        if looks.send(Look { theme, icons: icons.clone() }).is_err() {
            break;
        }
        wake();
    }
}

/// The desktop portal's settings, on the session bus.
struct Portal {
    proxy: zbus::blocking::Proxy<'static>,
}

impl Portal {
    fn connect() -> zbus::Result<Portal> {
        let bus = zbus::blocking::Connection::session()?;
        let proxy = zbus::blocking::Proxy::new(
            &bus,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )?;
        Ok(Portal { proxy })
    }

    /// The key of [`APPEARANCE`]: `ReadOne`, else `Read` for old portals.
    fn read(&self, key: &str) -> Option<OwnedValue> {
        let ask = |method: &str| self.proxy.call::<_, _, OwnedValue>(method, &(APPEARANCE, key)).ok();
        ask("ReadOne").or_else(|| ask("Read"))
    }

    /// The changes of [`APPEARANCE`], as they come: the iterator sleeps until the next one.
    fn changes(&self) -> zbus::Result<impl Iterator<Item = (String, String, OwnedValue)> + 'static> {
        let signals = self.proxy.receive_signal_with_args("SettingChanged", &[(0, APPEARANCE)])?;
        Ok(signals.filter_map(|m| m.body().deserialize::<(String, String, OwnedValue)>().ok()))
    }
}

/// COSMIC writes a theme as a burst of files: from the first change on, this long, then the theme is read.
const SETTLE: Duration = Duration::from_millis(100);

/// The folders, in the user's `cosmic` folder, of the theme's mode and of its dark and light sides.
const THEME_DIRS: [&str; 3] =
    ["com.system76.CosmicTheme.Mode", "com.system76.CosmicTheme.Dark", "com.system76.CosmicTheme.Light"];

/// Whether `path`, under the `cosmic` folder `root`, is part of the theme; never COSMIC's temporary files.
fn theme_file(root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let first = rel.components().next().and_then(|c| c.as_os_str().to_str());
    let temporary = path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(".atomicwrite"));
    first.is_some_and(|f| THEME_DIRS.contains(&f)) && !temporary
}

/// Whether an event may have changed what a file says: not a read, nor a change of its metadata alone, nor the
/// rename that pairs the two halves already reported.
fn changes_data(kind: &EventKind) -> bool {
    !matches!(
        kind,
        EventKind::Access(_)
            | EventKind::Modify(ModifyKind::Metadata(_))
            | EventKind::Modify(ModifyKind::Name(RenameMode::Both))
    )
}

/// Follows COSMIC's theme files under `user`, the user's `cosmic` folder, as COSMIC's own apps do: the system tells
/// of each change, nothing looks at the files in between. Once a burst has settled the theme is read again from
/// `user` and `system`; a theme other than the last one goes to `looks`, then `wake` wakes the window. The icons are
/// read again only with another icon theme. `Err` if `user` cannot be watched.
pub fn follow_cosmic(
    user: PathBuf,
    system: PathBuf,
    first: Look,
    looks: Sender<Look>,
    wake: impl Fn() + Send + 'static,
) -> notify::Result<()> {
    let (tx, rx) = mpsc::channel();
    let root = user.clone();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(e) = event
            && changes_data(&e.kind)
            && e.paths.iter().any(|p| theme_file(&root, p))
        {
            let _ = tx.send(());
        }
    })?;
    watcher.watch(&user, RecursiveMode::Recursive)?;
    std::thread::Builder::new()
        .name("tema-cosmic".into())
        .spawn(move || {
            let _watching = watcher;
            let mut last = first;
            // Asleep until the system tells of a change.
            while rx.recv().is_ok() {
                std::thread::sleep(SETTLE);
                while rx.try_recv().is_ok() {}
                let theme = Theme::load(&user, &system);
                if theme == last.theme {
                    continue;
                }
                let icons = if theme.icons == last.theme.icons {
                    last.icons.clone()
                } else {
                    Icons::system(theme.icons.as_deref())
                };
                last = Look { theme, icons };
                if looks.send(last.clone()).is_err() {
                    break;
                }
                wake();
            }
        })
        .map_err(notify::Error::io)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::tests::{ACCENT, container, dir, grey, mode, put};
    use eframe::egui::Color32;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::{Duration, Instant};
    use zbus::zvariant::Structure;

    #[test]
    fn only_the_theme_files_count() {
        let root = Path::new("/c");
        for yes in [
            "com.system76.CosmicTheme.Dark/v2/accent",
            "com.system76.CosmicTheme.Mode/v1/is_dark",
            "com.system76.CosmicTheme.Light",
        ] {
            assert!(theme_file(root, &root.join(yes)), "{yes}");
        }
        for no in [
            "com.system76.CosmicTheme.Dark/v2/.atomicwriteXYZ",
            "com.system76.CosmicTheme.Dark.Builder/v1/accent",
            "com.system76.CosmicPanel/v1/size",
        ] {
            assert!(!theme_file(root, &root.join(no)), "{no}");
        }
        assert!(!theme_file(root, Path::new("/altro/com.system76.CosmicTheme.Dark/v2/accent")));
    }

    #[test]
    fn a_cosmic_theme_change_arrives_once_settled() {
        let (user, system) = (dir("segui-cosmic/utente"), dir("segui-cosmic/sistema"));
        mode(&user, true);
        put(&user, true, "background", &container("#101010FF"));
        let light = user.join("com.system76.CosmicTheme.Light/v2");
        let panel = user.join("com.system76.CosmicPanel/v1");
        for d in [&light, &panel] {
            std::fs::create_dir_all(d).unwrap();
        }
        let first = Look { theme: Theme::load(&user, &system), icons: Icons::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        let woken = Arc::new(AtomicUsize::new(0));
        let w = Arc::clone(&woken);
        follow_cosmic(user.clone(), system, first, tx, move || {
            w.fetch_add(1, SeqCst);
        })
        .unwrap();
        // Like COSMIC: a temporary file, the light theme's files, then the mode.
        std::fs::write(light.join(".atomicwrite1234"), "x").unwrap();
        put(&user, false, "background", &container("#E0E0E0FF"));
        mode(&user, false);
        let look = rx.recv_timeout(Duration::from_secs(5)).expect("il tema nuovo");
        assert!(!look.theme.dark);
        assert_eq!(look.theme.background, grey(0xE0));
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "una raffica, un tema");
        assert_eq!(woken.load(SeqCst), 1);
        // Another app's settings: nothing.
        std::fs::write(panel.join("size"), "M").unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "le impostazioni del pannello");
        // A file after the burst still counts: no half theme stays.
        put(&user, false, "accent", ACCENT);
        let later = rx.recv_timeout(Duration::from_secs(5)).expect("l'accento");
        assert_eq!(later.theme.accent, Color32::from_rgb(0x11, 0x22, 0x33));
    }

    fn rgb(r: f64, g: f64, b: f64) -> Value<'static> {
        Value::from(Structure::from((r, g, b)))
    }

    fn owned(v: Value<'static>) -> OwnedValue {
        OwnedValue::try_from(v).unwrap()
    }

    fn appearance(key: &str, v: Value<'static>) -> (String, String, OwnedValue) {
        (APPEARANCE.into(), key.into(), owned(v))
    }

    #[test]
    fn the_wake_is_for_the_main_window() {
        let ctx = egui::Context::default();
        let wake = waker(ctx.clone());
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        }
        assert!(!ctx.has_requested_repaint_for(&egui::ViewportId::ROOT), "la finestra principale ferma");
        // The look arrives while the settings window draws a frame.
        let settings = crate::settings::settings_viewport_id();
        let viewports = std::iter::once((settings, egui::ViewportInfo::default())).collect();
        let input = egui::RawInput { viewport_id: settings, viewports, ..Default::default() };
        let mut out = ctx.run_ui(input, |_| wake());
        out.textures_delta.clear();
        assert!(ctx.has_requested_repaint_for(&egui::ViewportId::ROOT), "la finestra principale applica il tema");
    }

    #[test]
    fn portal_values() {
        assert_eq!(scheme(&Value::U32(1)), Some(true));
        assert_eq!(scheme(&Value::U32(0)), Some(false));
        assert_eq!(scheme(&Value::U32(2)), Some(false));
        assert_eq!(scheme(&Value::U32(7)), None);
        assert_eq!(scheme(&Value::Value(Box::new(Value::U32(1)))), Some(true), "Read, sui portali vecchi");
        assert_eq!(accent(&rgb(1.0, 0.5, 0.0)), Some(Color32::from_rgb(255, 128, 0)));
        assert_eq!(accent(&Value::Value(Box::new(rgb(1.0, 0.5, 0.0)))), Some(Color32::from_rgb(255, 128, 0)));
        assert_eq!(accent(&rgb(-1.0, 0.0, 0.0)), None, "fuori da 0..=1: nessun accento");
        assert_eq!(accent(&Value::U32(1)), None);
    }

    #[test]
    fn the_portal_look_follows_its_changes() {
        let read = |key: &str| match key {
            "color-scheme" => Some(owned(Value::U32(1))),
            "accent-color" => Some(owned(rgb(1.0, 0.5, 0.0))),
            _ => None,
        };
        let changes = vec![
            appearance("accent-color", rgb(1.0, 0.0, 0.0)),
            ("org.gnome.desktop.interface".into(), "color-scheme".into(), owned(Value::U32(2))),
            appearance("color-scheme", Value::U32(1)),
            appearance("color-scheme", Value::U32(2)),
        ];
        let (tx, rx) = std::sync::mpsc::channel();
        let woken = std::cell::Cell::new(0);
        follow_portal(read, changes.into_iter(), Icons::default(), tx, || woken.set(woken.get() + 1));
        let looks: Vec<Look> = rx.try_iter().collect();
        assert_eq!(looks.len(), 3, "l'avvio, l'accento, il chiaro");
        assert_eq!(woken.get(), 3);
        assert!(looks[0].theme.dark);
        assert_eq!(looks[0].theme.accent, Color32::from_rgb(255, 128, 0));
        assert_eq!(looks[1].theme.accent, Color32::RED);
        assert!(!looks[2].theme.dark);
        assert_eq!(looks[2].theme.accent, Color32::RED);
        // A portal that answers nothing is no portal: nothing sent, the sender closed.
        let (tx, rx) = std::sync::mpsc::channel();
        follow_portal(|_: &str| None, std::iter::empty(), Icons::default(), tx, || {});
        assert!(matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)));
    }

    #[test]
    fn the_first_look_waits_half_a_second_at_most() {
        let fallback = Look { theme: Theme::other(true, None), icons: Icons::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        drop(tx);
        let t = Instant::now();
        assert_eq!(first_look(&rx, Duration::from_secs(5), fallback.clone()).theme, fallback.theme);
        assert!(t.elapsed() < Duration::from_millis(100), "senza bus: subito");
        let (tx, rx) = std::sync::mpsc::channel::<Look>();
        let t = Instant::now();
        assert_eq!(first_look(&rx, Duration::from_millis(50), fallback.clone()).theme, fallback.theme);
        assert!(t.elapsed() >= Duration::from_millis(50), "un portale muto: l'attesa e basta");
        let light = Look { theme: Theme::other(false, None), icons: Icons::default() };
        tx.send(light.clone()).unwrap();
        assert_eq!(first_look(&rx, Duration::from_secs(5), fallback).theme, light.theme);
        assert_eq!(PORTAL_WAIT, Duration::from_millis(500));
    }

    #[test]
    fn no_cosmic_folder_nothing_to_watch() {
        let (tx, _rx) = std::sync::mpsc::channel();
        let missing = dir("cosmic-mancante").join("non-c-è");
        let first = Look { theme: Theme::fallback(true), icons: Icons::default() };
        assert!(follow_cosmic(missing.clone(), missing, first, tx, || {}).is_err());
    }

    #[test]
    fn a_new_look_reaches_every_window() {
        let ctx = egui::Context::default();
        let (tx, rx) = mpsc::channel();
        let mut current = Current::new(&ctx, Look { theme: Theme::fallback(true), icons: Icons::default() }, Some(rx));
        assert!(ctx.global_style().visuals.dark_mode);
        tx.send(Look { theme: Theme::fallback(false), icons: Icons::default() }).unwrap();
        let info = egui::ViewportId::from_hash_of("info");
        assert!(current.update(&ctx, &[crate::settings::settings_viewport_id(), info]));
        assert!(!ctx.global_style().visuals.dark_mode);
        assert!(!current.look.theme.dark);
        assert!(ctx.has_requested_repaint_for(&crate::settings::settings_viewport_id()));
        assert!(ctx.has_requested_repaint_for(&info));
    }

    #[test]
    fn no_new_look_changes_nothing() {
        let ctx = egui::Context::default();
        let mut current = Current::new(&ctx, Look { theme: Theme::fallback(true), icons: Icons::default() }, None);
        assert!(!current.update(&ctx, &[]));
    }
}
