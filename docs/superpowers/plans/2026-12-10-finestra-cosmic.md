# La finestra in stile COSMIC — piano

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** la finestra di `pc-client` prende e segue il tema del desktop, con la barra della variante B al posto del menu.

**Architecture:** si copiano da `../kindle-scribe-annotator/crates/viewer/src` i moduli `theme.rs`, `icons.rs`,
`widgets.rs`, `desktop.rs` con i loro test, adattati (icone, cartelle dei test, un pulsante a due stati). Un oggetto
`desktop::Current` tiene l'aspetto in uso e lo aggiorna a ogni fotogramma; la barra è una funzione `menu::bar` che
disegna e dice cosa è stato premuto; `app.rs` la usa al posto di `menu_bar`.

**Tech Stack:** Rust 2024, eframe/egui 0.38 (glow), egui_extras (svg), ron, notify, zbus.

**Spec:** `docs/superpowers/specs/2026-12-10-finestra-cosmic-design.md` (e, per il tema, la spec dell'annotatore che
nomina). Bozza approvata: Claude Design, tela «Screenshare in stile COSMIC».

## Global Constraints

- Mai push, mai `sudo`, niente `/tmp`: si scrive solo in questo progetto e in `../kindle-scribe-annotator`. Il Kindle
  lo tocca solo l'utente.
- Commit atomici in inglese, stile del progetto (`feat(pc-client): …`, `build(pc-client): …`), con le righe
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` e
  `Claude-Session: https://claude.ai/code/session_01GQnnCDVspZhdUkRA4Jj1HX`. Test controllati prima di ogni commit.
- **Non lanciare `cargo fmt`**: il progetto non è formattato con rustfmt e verrebbe riscritto tutto. Righe fino a
  circa 120 colonne, come il codice che c'è.
- Comandi: `./cargo.sh test -p pc-client`, `./cargo.sh clippy -p pc-client --all-targets` (oggi pulito: deve
  restarlo).
- Dipendenze, versioni esatte della spec: `eframe = { version = "0.38", features = ["glow"] }`,
  `egui_extras = { version = "0.38", default-features = false, features = ["svg"] }`, `ron = "0.12"`, `notify = "9"`,
  `zbus = { version = "5", default-features = false, features = ["async-io", "blocking-api"] }`.
- Testo dell'interfaccia in italiano. Nella barra mai l'indirizzo del Kindle né percorsi (è nella finestra condivisa).
- Le cartelle dei test sotto `target/unit-tmp/<nome>` (convenzione del progetto), non `target/test-viewer`.

## Review Focus

1. **Finestra stretta** (l'utente la restringe sotto i 600 px): il menu ☰ resta dentro la finestra; spariscono prima le
   parole dello stato. Test `the_bar_fits_a_narrow_window` (Task 4).
2. **Tema che cambia con Impostazioni o Informazioni aperte**: si ridisegnano anche loro, subito. Test
   `a_new_look_reaches_every_window` (Task 3).
3. **Barra mentre le Impostazioni sono aperte**: disattivata, come oggi (Connetti non deve partire con un modulo a
   metà). Test `the_bar_is_off_while_settings_are_open` (Task 4).
4. **Batteria scarica in tema chiaro**: rossa del tema (`destructive`), leggibile; sopra il 15% col colore del testo.
   Test `low_battery_is_marked_low` (Task 4).
5. **Riquadro di stato** solo quando serve: nessuno da connesso o dopo Disconnetti, l'icona solo da disconnesso. Test
   `the_warning_shows_only_while_disconnected` (Task 5).

---

### Task 1: eframe 0.38

**Files:**
- Modify: `crates/pc-client/Cargo.toml` (riga di `eframe`), `Cargo.lock`

**Interfaces:**
- Produces: egui 0.38 per i moduli copiati nei task seguenti.

- [ ] **Step 1:** in `crates/pc-client/Cargo.toml` `eframe = { version = "0.38", features = ["glow"] }`.
- [ ] **Step 2:** `./cargo.sh test -p pc-client` — Expected: tutti verdi (57 + 7 + 18 + 3 + 4 + 7; provato prima del
  piano: nessun errore, nessun avviso).
- [ ] **Step 3:** `./cargo.sh clippy -p pc-client --all-targets` — Expected: nessun avviso.
- [ ] **Step 4:** commit `build(pc-client): eframe 0.38` con `crates/pc-client/Cargo.toml` e `Cargo.lock`.

### Task 2: tema, icone e pulsanti

**Files:**
- Create: `crates/pc-client/src/theme.rs`, `crates/pc-client/src/icons.rs`, `crates/pc-client/src/widgets.rs`
  (copie dall'annotatore, test compresi)
- Modify: `crates/pc-client/src/lib.rs` (`pub mod theme; pub mod icons; pub mod widgets;`),
  `crates/pc-client/Cargo.toml` (`egui_extras`, `ron`)

**Interfaces:**
- Produces (come nell'annotatore): `theme::{Theme, States, cosmic_dirs, is_cosmic, accent_states, fonts}`,
  `Theme::{fallback(dark), other(dark, accent), load(user, system), apply(&self, ctx, before: Option<&Theme>)}`,
  i campi `background, text, divider, container, raised, button, icon_button, accent_button, accent, success,
  destructive, radius, font, icons`; `icons::{Icon, Icons}` con `Icons::{load, system, has, uri, image}`;
  `widgets::{HEIGHT, icon_button, text_button, separator, dot, status}`; `pub(crate) mod tests` in `theme.rs` con
  `dir, put, mode, container, ACCENT, grey`.
- Produces (nuovo): `Icon::{Connect, Disconnect, Fullscreen, Hud, Menu, Warning}`, `Icon::ALL: [Icon; 6]`, nomi
  `media-playback-start`, `media-playback-stop`, `view-fullscreen`, `utilities-system-monitor`, `open-menu`,
  `dialog-warning`; `widgets::toggle_button(ui: &mut Ui, theme: &Theme, icons: &Icons, icon: Icon, label: &str,
  hover: &str, on: bool, enabled: bool) -> Response`.

- [ ] **Step 1:** copia i tre file; adatta `Icon` (sopra), le cartelle dei test (`../../target/unit-tmp/…`) e i test
  delle icone ai nomi nuovi (`icons_come_from_the_theme_folder`, `adwaita_fills_in_by_name_in_any_context`: stesso
  controllo, icone di questo elenco). Togli da `theme.rs` e `widgets.rs` solo ciò che qui non serve e non ha un
  test che lo usi.
- [ ] **Step 2:** scrivi il test che fallisce, in `widgets.rs`:

```rust
#[test]
fn a_toggle_on_is_filled_like_a_button() {
    // Off: the icon buttons' colours; on: the plain buttons' (grey fill), like the mockup's HUD.
    let theme = Theme::fallback(true);
    assert_eq!(toggle_states(&theme, false), theme.icon_button);
    assert_eq!(toggle_states(&theme, true), theme.button);
}
```

- [ ] **Step 3:** `./cargo.sh test -p pc-client a_toggle_on` — Expected: FAIL, `toggle_states` non esiste.
- [ ] **Step 4:** `fn toggle_states(theme: &Theme, on: bool) -> States` e `toggle_button` (come `icon_button`, con
  quegli stati).
- [ ] **Step 5:** `./cargo.sh test -p pc-client` e clippy — Expected: verdi, inclusi i test copiati.
- [ ] **Step 6:** commit `feat(pc-client): theme, icons and buttons in COSMIC's style, from the annotator`.

### Task 3: il tema all'avvio e mentre cambia

**Files:**
- Create: `crates/pc-client/src/desktop.rs` (copia, test compresi)
- Modify: `crates/pc-client/src/lib.rs`, `crates/pc-client/Cargo.toml` (`notify`, `zbus`), `crates/pc-client/src/main.rs`,
  `crates/pc-client/src/app.rs` (`ViewerApp`, sfondo), `README.md` (la frase sul visualizzatore)

**Interfaces:**
- Consumes: Task 2.
- Produces: `desktop::{Look, start}` come nell'annotatore; nuovo
  `pub struct Current { pub look: Look, looks: Option<Receiver<Look>> }` con
  `Current::new(ctx: &egui::Context, look: Look, looks: Option<Receiver<Look>>) -> Current` (applica il tema con
  `apply(ctx, None)`) e `Current::update(&mut self, ctx: &egui::Context, others: &[ViewportId]) -> bool` (prende
  l'ultimo arrivato, lo applica con `apply(ctx, Some(&vecchio))`, chiede il ridisegno di ogni id in `others`; se è
  cambiato). `ViewerApp::new(ctx: &egui::Context, setup: AppSetup, look: Current) -> ViewerApp`, campo
  `look: Current`.

- [ ] **Step 1:** copia `desktop.rs` (adatta le cartelle dei test; il test della sveglia usa
  `crate::settings::settings_viewport_id()`, che qui esiste).
- [ ] **Step 2:** test che falliscono, in `desktop.rs`:

```rust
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
```

- [ ] **Step 3:** `./cargo.sh test -p pc-client new_look` — Expected: FAIL, `Current` non esiste.
- [ ] **Step 4:** `Current` in `desktop.rs`.
- [ ] **Step 5:** in `app.rs`: `ViewerApp::new` prende `look: Current`; all'inizio di `ui` chiama
  `self.look.update(&ctx, &aperte)` con `settings_viewport_id()` se le Impostazioni sono aperte e
  `ViewportId::from_hash_of("info")` se lo sono le Informazioni (un `const` o una `fn info_viewport_id()` in `app.rs`,
  usata anche da `show_info`); lo sfondo `BACKGROUND` diventa `self.look.look.theme.container` (via la costante). In
  `main.rs`, come nell'annotatore: `desktop::start(cc.egui_ctx.clone(), XDG_CURRENT_DESKTOP)`,
  `egui_extras::install_image_loaders`, `Current::new(&cc.egui_ctx, look, Some(looks))`.
- [ ] **Step 6:** README: nella frase su «The viewer is a native window (egui/eframe)» aggiungi che segue il tema del
  desktop (COSMIC dai suoi file, gli altri dal portale), anche quando cambia.
- [ ] **Step 7:** `./cargo.sh test -p pc-client` e clippy — Expected: verdi; i test di `desktop.rs` copiati passano
  (quello del watcher scrive sotto `target/unit-tmp`).
- [ ] **Step 8:** commit `feat(pc-client): the window takes the desktop's theme and follows it`.

### Task 4: la barra

**Files:**
- Modify: `crates/pc-client/src/menu.rs` (stato, batteria, `bar`), `crates/pc-client/src/app.rs` (`menu_bar` →
  `menu::bar`, `settings_notice`)

**Interfaces:**
- Consumes: Task 2 (`widgets::*`, `Icon`), Task 3 (`self.look.look.{theme, icons}`).
- Produces:
  - `pub enum Tone { Good, Quiet }`; `status_badge(status, manual_disconnect) -> (&'static str, Tone)`: Connesso →
    `Good`, Connessione… e Disconnesso → `Quiet` (le costanti `GREEN`, `YELLOW`, `GREY`, `RED` spariscono).
  - `BatteryBadge { text, percent, low: bool }` al posto di `color`; `low` quando `percent <= LOW_BATTERY`.
  - `pub struct Bar<'a> { pub connected: bool, pub hud: bool, pub enabled: bool, pub status: (&'a str, Tone),
    pub battery: Option<BatteryBadge> }`, `pub enum BarAction { Connect, Disconnect, Fullscreen, Hud, Settings, Info }`,
    `pub fn bar(ui: &mut egui::Ui, theme: &Theme, icons: &Icons, bar: &Bar) -> (Option<BarAction>, egui::Rect)` (il
    rettangolo è quello del pulsante ☰).

La barra, alta 48 px, sfondo `theme.background`, margini 8 px come nell'annotatore; da sinistra: `text_button`
Connetti (`Icon::Connect`, accento) se `!connected`, altrimenti Disconnetti (`Icon::Disconnect`, normale); `separator`;
`icon_button` Schermo intero (hover «Schermo intero (F11)»); `toggle_button` HUD (label «HUD», hover «HUD diagnostico
(F12)», `on = hud`); a destra, da destra a sinistra: il ☰ (`Icon::Menu`, un menu egui a comparsa con «Impostazioni…» e
«Informazioni»), la batteria (`paint_battery` e la percentuale, colore `destructive` se `low`, altrimenti
`theme.icon_button.on`), `widgets::status` (colore `success` per `Good`, `theme.icon_button.on` per `Quiet`). Tutto
disattivato se `!enabled`. In `app.rs` `BarAction` fa quello che facevano le voci del menu; a schermo intero la barra
non c'è.

Testo esatto di `settings_notice`: `"impostazioni non valide: correggile nelle Impostazioni, dal menu in alto a
destra"` e `"nessun Kindle configurato: apri le Impostazioni dal menu in alto a destra"`.

- [ ] **Step 1:** test che falliscono, in `menu.rs` (aggiorna anche `badge_for_each_status`,
  `manual_disconnect_shows_disconnected`, `low_battery_is_red` → `low_battery_is_marked_low`):

```rust
#[test]
fn low_battery_is_marked_low() {
    let low = |percent, charging| battery_badge(&Status::Connected, false, Some(Battery { percent, charging })).unwrap().low;
    assert!(low(LOW_BATTERY, false));
    assert!(low(LOW_BATTERY, true));
    assert!(!low(LOW_BATTERY + 1, false));
}

#[test]
fn the_bar_fits_a_narrow_window() {
    // 400 px: the menu stays inside, the status words give way first.
    let menu = bar_in(400.0, true);
    assert!(menu.max.x <= 400.0, "menu outside: {menu:?}");
}

#[test]
fn the_bar_is_off_while_settings_are_open() {
    // A click on Connetti with the bar off does nothing.
    assert_eq!(click_first_button(false), None);
    assert_eq!(click_first_button(true), Some(BarAction::Connect));
}
```

Anche `battery_badge_shows_only_the_percentage` passa a `low: false`. `bar_in(width,
enabled)` gira un fotogramma con `bar` in un `Panel::top` largo `width` e ritorna il rettangolo del ☰; `click_first_button(enabled)`
gira due fotogrammi (il secondo con un clic al centro di Connetti, ricavato dal primo) e ritorna l'azione.

- [ ] **Step 2:** `./cargo.sh test -p pc-client menu::` — Expected: FAIL, `low`, `bar`, `BarAction` non esistono.
- [ ] **Step 3:** implementa `Tone`, `BatteryBadge.low`, `Bar`, `BarAction`, `bar`; in `app.rs` sostituisci
  `menu_bar` e aggiorna `settings_notice` e il suo test `invalid_config_has_its_own_notice`.
- [ ] **Step 4:** `./cargo.sh test -p pc-client` e clippy — Expected: verdi.
- [ ] **Step 5:** commit `feat(pc-client): COSMIC-style bar instead of the menu bar`.

### Task 5: il riquadro di stato

**Files:**
- Modify: `crates/pc-client/src/app.rs` (`draw_overlay`, costante `OVERLAY`)

**Interfaces:**
- Consumes: Task 2, Task 3.
- Produces: `pub fn overlay_warns(status: &Status) -> bool` (vero solo per `Status::Disconnected`).

Stesso posto (`overlay_origin`) e stesso testo di oggi; sfondo `theme.raised`, angoli `theme.radius`, riga principale
col colore del testo del tema, dettaglio con `theme.icon_button.on`; a sinistra del testo l'icona `Icon::Warning` a 16 px
in `theme.destructive` quando `overlay_warns`. Senza icona nel tema, solo il testo.

- [ ] **Step 1:** test che fallisce, in `app.rs`:

```rust
#[test]
fn the_warning_shows_only_while_disconnected() {
    let now = Instant::now();
    assert!(overlay_warns(&Status::Disconnected { retry_at: now, reason: String::new() }));
    assert!(!overlay_warns(&Status::Connecting));
    assert!(!overlay_warns(&Status::Connected));
}
```

- [ ] **Step 2:** `./cargo.sh test -p pc-client the_warning_shows` — Expected: FAIL, `overlay_warns` non esiste.
- [ ] **Step 3:** `overlay_warns` e il nuovo `draw_overlay`.
- [ ] **Step 4:** `./cargo.sh test -p pc-client` e clippy — Expected: verdi; i test di oggi sul riquadro
  (`overlay_goes_below_the_hud`, `connected_has_no_overlay`, …) passano senza cambiarli.
- [ ] **Step 5:** commit `feat(pc-client): the status box in the theme's colours`.
