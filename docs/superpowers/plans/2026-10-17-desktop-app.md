# Viewer come app desktop — piano di implementazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** il viewer diventa un'app desktop. Ha barra dei menu, impostazioni salvate in una finestra separata, informazioni, connetti/disconnetti, schermo intero del solo canvas, errori ssh leggibili, e si installa con `make install` oppure con un installer `.run` da copiare.

**Architecture:** in `pc-client` la logica nuova sta in moduli puri e testati: configurazione, chiave pubblica, diagnosi degli errori ssh, ricerca del demone, decisioni di avvio e stato. La UI egui in `app.rs` resta un sottile strato di disegno sopra questi moduli. L'impacchettamento (`Makefile`, `.desktop`, icona SVG, script `.run`) sta in `packaging/` ed è verificato installando in una cartella dentro il progetto.

**Tech Stack:** Rust 1.99, eframe/egui 0.37 (glow), `serde` + `toml`, `ssh-keygen` (per derivare la chiave pubblica), make, sh.

**Spec:** `docs/superpowers/specs/2026-10-17-ui-installer-design.md` (e `docs/report.md` per il contesto).

## Global Constraints

- **Nessun file fuori dalla cartella del progetto durante lo sviluppo.** Test e prove usano `CARGO_TARGET_TMPDIR`, `target/` o `.cache/`; se serve un `XDG_CONFIG_HOME`, va dentro il progetto. Mai `sudo make install` da parte di chi sviluppa.
- `./cargo.sh` per compilare sul PC, `./build-kindle.sh` per il demone.
- Le funzioni che leggono l'ambiente prendono i valori come parametri (`xdg`, `home`, `exe`, `cwd`), così i test non modificano variabili d'ambiente globali.
- Testi dell'interfaccia in italiano, esattamente come nella spec:
  - stato: «Connesso», «Connessione…», «Disconnesso» (pallino verde, giallo, grigio);
  - menu: «Kindle» → «Connetti»/«Disconnetti», «Impostazioni…»; «Vista» → «Schermo intero»; «Aiuto» → «Informazioni»;
  - errori ssh: le quattro frasi della spec, alla lettera;
  - nota CLI: «avviato da riga di comando: le modifiche valgono dal prossimo avvio»;
  - chiave assente: «nessuna chiave pubblica trovata».
- Configurazione: `<config_dir>/config.toml` con `host`, `port`, `identity` (facoltativo), e `<config_dir>/known_hosts`, dove `config_dir` = `$XDG_CONFIG_HOME/kindle-screenshare` oppure `$HOME/.config/kindle-screenshare`. Porta predefinita **2022**, utente ssh **root**.
- Installazione:
  - `$PREFIX/bin/kindle-screenshare`
  - `$PREFIX/share/kindle-screenshare/kindle-daemon`
  - `$PREFIX/share/applications/kindle-screenshare.desktop`
  - `$PREFIX/share/icons/hicolor/scalable/apps/kindle-screenshare.svg`
  - `PREFIX` predefinito `/usr/local`, supporto a `DESTDIR`.
  - L'app id della finestra resta `kindle-screenshare` e il titolo «Kindle Scribe».
- Nessuna regressione: `--kindle HOST [--port --identity --known-hosts --daemon]` e `-- COMANDO…` continuano a funzionare.

## Review Focus

1. **`config.toml` corrotto o con valori non validi** (modificato a mano): l'app parte, apre Impostazioni con l'errore, non va in panic. Test: `corrupt_config_is_an_error_not_a_panic` (Task 1), `startup_with_bad_config_opens_settings_with_error` (Task 4).
2. **ssh fallisce lanciando dall'icona** (Dropbear spento, chiave non autorizzata, IP cambiato): motivo chiaro sul canvas, dettaglio in Impostazioni. Test: `ssh_like_failure_is_explained` (Task 3).
3. **Demone mancante lanciando dall'icona**: messaggio visibile, non solo su stderr. Test: `missing_daemon_becomes_a_visible_notice` (Task 4).
4. **Installer lanciato due volte, o disinstallazione di qualcosa già rimosso**: nessun errore, stato finale coerente. Verifica: Task 6, Step 3.
5. **Prima configurazione con la cartella `~/.config/kindle-screenshare` inesistente**: Salva la crea, e ssh trova la cartella per `known_hosts`. Test: `save_creates_the_directory` (Task 1); `ensure_config_dir` prima di connettersi (Task 4).

---

### Task 1: configurazione

**Files:**
- Create: `crates/pc-client/src/config.rs`, `crates/pc-client/tests/config.rs`
- Modify: `crates/pc-client/src/lib.rs`, `crates/pc-client/Cargo.toml`

**Interfaces:**
- Produces (in `pc_client::config`):
  - `#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)] pub struct Config { pub host: String, pub port: u16, #[serde(default, skip_serializing_if = "Option::is_none")] pub identity: Option<PathBuf> }`
  - `pub const DEFAULT_PORT: u16 = 2022;`
  - `pub fn config_dir_from(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf>`
  - `pub fn load(dir: &Path) -> Result<Option<Config>, String>` (`Ok(None)` se il file non esiste)
  - `pub fn save(dir: &Path, cfg: &Config) -> io::Result<()>` (crea la cartella; scrive con un rename atomico)
  - `pub struct FieldErrors { pub host: Option<String>, pub port: Option<String> }`
  - `pub fn validate(host: &str, port: &str, identity: &str, home: Option<&Path>) -> Result<Config, FieldErrors>`: host senza spazi e non vuoto, porta 1–65535, identity vuota → `None`, `~/` espanso con `home`.

- [ ] **Step 1:** `./cargo.sh add -p pc-client serde --features derive` e `./cargo.sh add -p pc-client toml`.
- [ ] **Step 2: Test che falliscono** (`tests/config.rs`, cartelle sotto `CARGO_TARGET_TMPDIR`):
  - `config_dir_prefers_xdg_then_home` (`(Some("/x"), Some("/h"))` → `/x/kindle-screenshare`; `(None, Some("/h"))` → `/h/.config/kindle-screenshare`; `(None, None)` → `None`).
  - `save_creates_the_directory` (Review Focus 5) e poi `load` restituisce lo stesso `Config`.
  - `missing_file_loads_none`.
  - `corrupt_config_is_an_error_not_a_panic` (Review Focus 1: `host = [` → `Err` non vuoto).
  - `validate_rejects_bad_fields` (host `""` e `"a b"` → errore su host; porta `"0"`, `"abc"`, `"70000"` → errore su porta).
  - `validate_expands_tilde_and_empty_identity` (`"~/.ssh/k"` con home `/h` → `Some("/h/.ssh/k")`; `""` → `None`).
- [ ] **Step 3:** `./cargo.sh test -p pc-client --test config` → FAIL.
- [ ] **Step 4:** implementa `config.rs`.
- [ ] **Step 5:** `./cargo.sh test -p pc-client --test config` → 6 PASS.
- [ ] **Step 6:** `git commit -m "feat(pc-client): saved connection settings"`.

---

### Task 2: chiave pubblica da mostrare

**Files:**
- Create: `crates/pc-client/src/keys.rs`, `crates/pc-client/tests/keys.rs`

**Interfaces:**
- Produces: `pub fn public_key(identity: Option<&Path>, home: &Path) -> Result<String, String>`:
  - con `identity`: legge `<identity>.pub`; se manca, usa `ssh-keygen -y -f <identity>` con stdin nullo;
  - senza `identity`: il primo che esiste fra `home/.ssh/id_ed25519.pub`, `id_ecdsa.pub`, `id_rsa.pub`;
  - il risultato è la riga ripulita dagli spazi; se non c'è nulla, `Err("nessuna chiave pubblica trovata")`.

- [ ] **Step 1: Test che falliscono** (`tests/keys.rs`, chiavi create con `ssh-keygen -t ed25519 -N "" -f <tmp>/…`):
  - `reads_the_pub_next_to_the_identity`;
  - `derives_the_pub_when_missing` (rimuovi il `.pub`: il risultato inizia come il `.pub` originale, cioè tipo e chiave);
  - `falls_back_to_standard_names_in_home` (`<tmp>/home/.ssh/id_ed25519.pub`);
  - `reports_when_nothing_is_found`.
- [ ] **Step 2:** `./cargo.sh test -p pc-client --test keys` → FAIL.
- [ ] **Step 3:** implementa `keys.rs`.
- [ ] **Step 4:** `./cargo.sh test -p pc-client --test keys` → 4 PASS.
- [ ] **Step 5:** `git commit -m "feat(pc-client): find the public key to authorize on the Kindle"`.

---

### Task 3: errori ssh leggibili

**Files:**
- Create: `crates/pc-client/src/sshdiag.rs`
- Modify: `crates/pc-client/src/connection.rs`, `crates/pc-client/tests/connection.rs`

**Interfaces:**
- Produces:
  - `pub fn explain(stderr: &str) -> Option<&'static str>`: cerca, senza distinguere maiuscole, `connection refused`, `permission denied`, `host key verification failed` o `remote host identification has changed`, `no route to host` o `connection timed out` o `network is unreachable`, e restituisce la frase corrispondente della spec;
  - `Shared` guadagna `pub last_error: Option<String>`, l'ultima riga non vuota dello stderr del comando.
- `connection.rs`:
  - lo stderr del figlio passa da `inherit` a `piped`;
  - un thread lo legge riga per riga, ripete ogni riga sul nostro stderr e aggiorna `Shared::last_error`;
  - se la sessione finisce senza `Hello` e senza watchdog, il motivo è `explain(stderr della sessione)` se trova qualcosa, altrimenti quello attuale col codice di uscita.

- [ ] **Step 1: Test che falliscono:**
  - in `sshdiag.rs`: `explains_the_common_ssh_failures` (una riga reale per caso, per esempio `ssh: connect to host 1.2.3.4 port 2022: Connection refused`, più `Permission denied (publickey).`, `Host key verification failed.`, `ssh: connect to host … No route to host`), `unknown_text_is_not_explained`.
  - in `tests/connection.rs`: `ssh_like_failure_is_explained` (Review Focus 2). Con `sh -c "echo 'ssh: connect to host 1.2.3.4 port 2022: Connection refused' >&2; exit 255"`: reason uguale a `"il Kindle rifiuta la connessione: avvia Dropbear SSH sul Kindle"` e `last_error` che contiene `"Connection refused"`.
- [ ] **Step 2:** `./cargo.sh test -p pc-client` → i nuovi test FAIL.
- [ ] **Step 3:** implementa `sshdiag.rs` e le modifiche a `connection.rs`. I test esistenti restano verdi; in particolare `command_exiting_before_hello_reports_exit_code` vale quando stderr non contiene casi noti.
- [ ] **Step 4:** `./cargo.sh test -p pc-client` → tutto PASS.
- [ ] **Step 5:** `git commit -m "feat(pc-client): readable ssh errors without a terminal"`.

---

### Task 4: destinazione, avvio e stato

**Files:**
- Create: `crates/pc-client/src/target.rs`, `crates/pc-client/tests/target.rs`
- Modify: `crates/pc-client/src/main.rs`, `crates/pc-client/src/lib.rs`

**Interfaces:**
- Consumes: `Config`, `load`, `config_dir_from` (Task 1); `KindleTarget`, `kindle_command` (esistenti).
- Produces (in `pc_client::target`):
  - `pub fn find_daemon(explicit: Option<&Path>, exe: &Path, cwd: &Path) -> Option<PathBuf>`: `explicit` se è un file, poi `<exe dir>/../share/kindle-screenshare/kindle-daemon`, poi `cwd/target/armv7-unknown-linux-musleabihf/release/kindle-daemon`.
  - `#[derive(Clone, Debug, PartialEq, Eq)] pub enum Source { Command(Vec<String>), CliKindle(KindleTarget), Config }` — da dove viene la destinazione della sessione.
  - `#[derive(Debug, PartialEq, Eq)] pub enum Startup { Connect(Vec<String>), OpenSettings { error: Option<String> }, Notice(String) }`.
  - `pub fn startup(source: &Source, loaded: Result<Option<Config>, String>, known_hosts: &Path, daemon: Option<PathBuf>) -> Startup`:
    - `Command` → `Connect(cmd)`;
    - `CliKindle` senza demone → `Notice`, altrimenti `Connect(kindle_command)`;
    - `Config` con `Ok(Some)` e demone → `Connect`, con `Ok(Some)` senza demone → `Notice`;
    - `Ok(None)` → `OpenSettings { error: None }`;
    - `Err(e)` → `OpenSettings { error: Some(e) }`.
  - Testo di `Notice` per il demone mancante: `"demone non trovato: compila con make o reinstalla"`.
  - `pub fn kindle_target(cfg: &Config, known_hosts: &Path, daemon: &Path) -> KindleTarget` (host `root@<cfg.host>`).
- `main.rs`:
  - CLI: `--kindle` facoltativo, `-- COMANDO` facoltativo, nessuno dei due obbligatorio, mutuamente esclusivi;
  - `--known-hosts` predefinito `<config_dir>/known_hosts`; `--daemon` facoltativo, risolto con `find_daemon`;
  - calcola `Source` e passa tutto a `ViewerApp`, nel Task 5;
  - `ensure_config_dir`, cioè `create_dir_all`, prima di ogni connessione a un Kindle.

- [ ] **Step 1: Test che falliscono** (`tests/target.rs`):
  - `find_daemon_prefers_explicit_then_installed_then_dev`;
  - `startup_connects_with_a_valid_config`;
  - `startup_without_config_opens_settings`;
  - `startup_with_bad_config_opens_settings_with_error` (Review Focus 1);
  - `missing_daemon_becomes_a_visible_notice` (Review Focus 3);
  - `command_source_ignores_the_config`;
  - `kindle_target_uses_root_and_config_values`.
- [ ] **Step 2:** `./cargo.sh test -p pc-client --test target` → FAIL.
- [ ] **Step 3:** implementa `target.rs` e la nuova CLI in `main.rs`; per ora `main.rs` passa `Startup` al `ViewerApp` esistente.
- [ ] **Step 4:** `./cargo.sh test -p pc-client` → tutto PASS; `missing_daemon_binary_is_reported_at_startup` (in `tests/kindle.rs`) va adeguato al nuovo comportamento, cioè al `Notice` invece dell'uscita: ruling.
- [ ] **Step 5:** `git commit -m "feat(pc-client): connection source, daemon lookup and startup"`.

---

### Task 5: barra dei menu, impostazioni, informazioni, schermo intero

**Files:**
- Create: `crates/pc-client/src/menu.rs`, `crates/pc-client/src/settings.rs`
- Modify: `crates/pc-client/src/app.rs`, `crates/pc-client/src/main.rs`

**Interfaces:**
- Consumes: Task 1–4; `Connection`, `spawn`, `Status`.
- Produces:
  - `menu.rs`: `pub fn status_badge(status: &Status, manual_disconnect: bool) -> (&'static str, Color32)`. «Connesso» va in verde `#2E7D32`; «Connessione…» in giallo `#F9A825`; «Disconnesso» in grigio `#9E9E9E`, sia per `Disconnected` sia per la disconnessione manuale.
  - `settings.rs`: `pub struct SettingsForm { pub host: String, pub port: String, pub identity: String, pub errors: FieldErrors, pub public_key: Result<String, String>, pub last_error: Option<String>, pub cli_note: bool }`; `fn from_config(cfg: Option<&Config>) -> SettingsForm` (porta predefinita `"2022"`); `fn refresh_public_key(&mut self, home: &Path)`; `fn submit(&mut self, home: Option<&Path>) -> Option<Config>` (`None` con errori nel form).
  - `ViewerApp` guadagna:
    - `source: Source`, `config_dir: PathBuf`, `connection: Option<Connection>`, `manual_disconnect: bool`, `notice: Option<String>`, `settings: Option<SettingsForm>`, `info_open: bool`;
    - `fn connect(&mut self)`, che ricalcola il comando da `source` e configurazione;
    - `fn disconnect(&mut self)`, che fa drop della `Connection`, imposta `manual_disconnect = true` e lascia il canvas com'è.
- UI:
  - **Barra dei menu** (`egui::Panel::top` + `MenuBar`) con i menu e le voci dei Global Constraints, e a destra lo `status_badge`. Mentre Impostazioni è aperta, la barra è disabilitata.
  - **Impostazioni** e **Informazioni**: `ctx.show_viewport_immediate` con finestre separate «Impostazioni» (480×360) e «Informazioni» (400×220). Chiudere la finestra vale come Annulla.
    - Impostazioni: campi `host`, `port`, `identity`; la chiave pubblica in un `TextEdit` multilinea in sola lettura, con il pulsante «Copia» (`ctx.copy_text`); «Ultimo errore» se presente; la nota CLI se `source` non è `Config`; i pulsanti «Salva» e «Annulla».
    - Salva fa `config::save`. Se `source == Config` e non c'è disconnessione manuale, poi `connect()`.
    - Informazioni: nome «Kindle Scribe Screenshare», versione `env!("CARGO_PKG_VERSION")`, una riga di descrizione, versione del protocollo `protocol::VERSION`, percorso del file di configurazione.
  - **Schermo intero**: F11 o «Vista → Schermo intero» invia `ViewportCommand::Fullscreen(!attuale)`; Esc esce se attivo. Con `ctx.input(|i| i.viewport().fullscreen) == Some(true)` la barra dei menu non viene disegnata.
  - L'overlay di disconnessione si disegna solo se `!manual_disconnect`; se `notice` è impostato, mostra quello.

- [ ] **Step 1: Test che falliscono** (moduli `tests` in `menu.rs` e `settings.rs`):
  - `badge_for_each_status`;
  - `manual_disconnect_shows_disconnected`;
  - `form_defaults_to_port_2022`;
  - `submit_reports_field_errors_and_keeps_the_form`;
  - `submit_returns_a_config`.
- [ ] **Step 2:** `./cargo.sh test -p pc-client --lib` → FAIL.
- [ ] **Step 3:** implementa `menu.rs`, `settings.rs` e la UI in `app.rs`.
- [ ] **Step 4:** `./cargo.sh test --workspace` → tutto PASS; `./cargo.sh clippy --workspace --all-targets` senza warning.
- [ ] **Step 5: Smoke test** (senza screenshot), con `XDG_CONFIG_HOME=$PWD/.cache/xdg`:
  - `timeout 6 ./target/release/pc-client -- ./target/release/fake-kindle` → esce solo per il timeout, stderr senza panic;
  - `timeout 6 ./target/release/pc-client`, senza configurazione → nessun panic.
- [ ] **Step 6:** `git commit -m "feat(pc-client): menu bar, settings and info windows, fullscreen"`.

---

### Task 6: icona, `.desktop`, Makefile e installer

**Files:**
- Create: `packaging/kindle-screenshare.desktop`, `packaging/kindle-screenshare.svg`, `packaging/installer.sh`, `Makefile`
- Modify: `.gitignore` (`dist/`), `docs/report.md` (sezione «Come si usa», D20)

**Interfaces:**
- `.desktop`:
  - `Type=Application`, `Name=Kindle Scribe`;
  - `Comment=Mostra lo schermo del Kindle Scribe in una finestra`;
  - `Exec=kindle-screenshare`, `Icon=kindle-screenshare`, `Terminal=false`;
  - `Categories=Utility;Graphics;`, `StartupWMClass=kindle-screenshare`.
- **Icona SVG**, 128×128 viewBox:
  - tablet chiaro con bordo scuro;
  - righe di quaderno;
  - un tratto di penna;
  - un puntino rosso `#E53935`;
  - nessun testo, leggibile a 32 px.
- **`Makefile`**:
  - `VERSION` letta da `Cargo.toml` (`[workspace.package] version`);
  - target `build` (viewer release più demone), `install` e `uninstall` (`PREFIX ?= /usr/local`, `DESTDIR`; `install` non compila e fallisce con un messaggio se mancano i binari), `installer`.
- **Installer `dist/kindle-screenshare-$(VERSION)-x86_64.run`**: `packaging/installer.sh` più il marcatore `__ARCHIVE__` più un `tar.gz` con `bin/`, `share/…`.
  - Opzioni: `--prefix DIR` (predefinito `/usr/local`), `--uninstall`.
  - Copia i file con `install -D`.
  - Esegue `gtk-update-icon-cache -q -t -f <prefix>/share/icons/hicolor` e `update-desktop-database -q <prefix>/share/applications` solo se esistono, ignorando gli errori.
  - Stampa cosa ha fatto.

- [ ] **Step 1:** scrivi i file. `desktop-file-validate packaging/kindle-screenshare.desktop` se il comando esiste → nessun errore.
- [ ] **Step 2:** `make build && make installer` → il file `.run` esiste ed è eseguibile.
- [ ] **Step 3: Verifica** (Review Focus 4), tutto dentro il progetto:
  - `./dist/…run --prefix $PWD/target/test-install` lanciato due volte → successo, e i quattro file esistono;
  - `make install PREFIX=$PWD/target/test-install-make` → stessi file;
  - `--uninstall --prefix …` lanciato due volte → successo, file rimossi.
- [ ] **Step 4:** anteprima PNG dell'icona (solo per guardarla), non committata.
- [ ] **Step 5:** aggiorna il report: D20 e «Come si usa» con `make install` e l'installer. `git commit -m "feat: desktop entry, icon, make install and a self-extracting installer"`.
