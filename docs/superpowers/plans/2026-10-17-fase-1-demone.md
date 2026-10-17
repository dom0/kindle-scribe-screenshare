# Fase 1 — Demone sul Kindle e client `--kindle`: piano di implementazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `pc-client --kindle root@192.168.1.161` copia il demone in `/tmp` del Kindle, lo avvia via ssh e mostra in tempo reale lo schermo vero, con scansione guidata dalla penna, rotazioni e riconnessione dopo lo standby.

**Architecture:** nuovo crate `kindle-daemon`, compilato per il Kindle con `./build-kindle.sh`. Legge la penna da evdev, decide cosa scansionare con uno scheduler, copia dal framebuffer solo la zona utile e la invia con `sender::Session`. La logica (mappatura penna, parsing eventi, scheduler, ciclo principale) è pura o generica su trait, quindi si testa sul PC. Solo l'accesso a `/dev/fb0` e `/dev/input` è specifico del dispositivo e si verifica sul Kindle. `sender` guadagna il diff per regione; `pc-client` guadagna la modalità `--kindle`, che costruisce il comando ssh di deploy e avvio, e tre irrobustimenti emersi dalla revisione della Fase 0.

**Tech Stack:** Rust 1.99, edition 2024; `libc` (ioctl, mmap, poll, `input_event`), `clap`, crate esistenti `protocol` e `sender`.

**Spec:** `docs/report.md` — §4 (demone, rotazione, tabella penna/framebuffer), D3, D4, D9, D10, D12, D13, D16; §7 (risultati T1–T7, T6b).

## Global Constraints

- **Nessun file fuori dalla cartella del progetto.** Sul PC `./cargo.sh …`; per il Kindle `./build-kindle.sh --release -p kindle-daemon` (binario in `target/armv7-unknown-linux-musleabihf/release/kindle-daemon`). Temporanei dei test in `env!("CARGO_TARGET_TMPDIR")`.
- **Sul Kindle si scrive solo `/tmp/kindle-daemon` (e `/tmp/kindle-daemon.new`)**. `/dev/fb0` solo `PROT_READ`, `/dev/input/*` solo `O_RDONLY`, **mai `EVIOCGRAB`**. Nient'altro va modificato sul dispositivo. Le azioni sull'interfaccia del Kindle le fa l'utente; i controlli via ssh sono in sola lettura.
- `kindle-daemon` dipende solo da Rust puro, `libc`, `clap`, `protocol`, `sender`.
- Protocollo invariato (`VERSION = 1`). In `Geometry` la rotazione è **sempre `R0`**: il framebuffer contiene sempre l'immagine dritta (report §4).
- Lo stdout del demone è riservato al protocollo; log solo su stderr.
- **Heartbeat**: il demone invia un `FrameEnd` almeno **ogni 1 s**; il watchdog del client scatta dopo **5 s** (`Timeouts::default()`).
- Fatti del dispositivo (report §4). Penna grezza X 0–15624, Y 0–20832:

  | `rotate` | Framebuffer (larghezza×altezza, stride) | Penna → pixel |
  |---|---|---|
  | 3 | 1860×2480, 1872 | `(X·w/Xmax, Y·h/Ymax)` |
  | 1 | 1860×2480, 1872 | `((Xmax−X)·w/Xmax, (Ymax−Y)·h/Ymax)` |
  | 2 | 2480×1860, 2480 | `((Ymax−Y)·w/Ymax, X·h/Xmax)` |
  | 0 | (non misurato) | `(Y·w/Ymax, (Xmax−X)·h/Xmax)` — ipotesi per simmetria |
- Costanti dello scheduler: attivo **33 ms** (30 Hz); scansione completa ogni **500 ms** da attivo e ogni **1000 ms** a riposo; resta attivo **2 s** dopo che la penna si allontana; margine attorno alla penna **96 px**; tile **64**.
- SSH dal client: porta **2022**, `-o BatchMode=yes -o ConnectTimeout=10 -o ServerAliveInterval=2 -o ServerAliveCountMax=3 -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=<known_hosts>`; `known_hosts` predefinito `kindle-setup/known_hosts`.
- Nei passi di verifica, `ssh …` = `ssh -p 2022 -i ~/.ssh/id_ed225519 -o IdentitiesOnly=yes -o BatchMode=yes -o UserKnownHostsFile=kindle-setup/known_hosts root@192.168.1.161`.
- Nuovi testi in italiano, esattamente: `"il comando è terminato prima di rispondere (codice N)"` e `"il comando è stato terminato da un segnale prima di rispondere"`.

## Review Focus

1. **Cambio di rotazione durante la sessione** (quaderno ↔ PDF in orizzontale): nuova geometria e nuovo stride. Il demone non deve copiare con i valori vecchi, e il viewer riceve una nuova `Geometry` più un keyframe. Test: `geometry_change_sends_new_geometry_and_keyframe` (Task 5), `copy_rect_never_reads_past_source` (Task 3).
2. **Coordinate penna fuori range o in rotazione 0 (non misurata)**: coordinate schermo limitate ai bordi, nessun panic. Test: `pen_mapping_is_clamped_for_every_rotation` (Task 2).
3. **ssh fallisce prima che il demone parta** (Kindle in standby, Dropbear spento, IP sbagliato): il client mostra un motivo con il codice di uscita e riprova con attese crescenti. Test: `command_exiting_before_hello_reports_exit_code`, `attempts_keep_growing_when_daemon_dies_after_hello` (Task 6).
4. **Il demone sopravvive al client** (finestra chiusa, Ctrl+C, ssh caduto): deve uscire su EOF di stdin o broken pipe. Test: `daemon_exits_when_commands_closed` (Task 5), più il controllo `ps` sul Kindle (Task 7).
5. **Dati evdev parziali o strani** (letture a metà evento, codici sconosciuti): ignorati senza panic. Test: `parse_events_ignores_trailing_partial_event` (Task 2).

---

### Task 1: `sender` — regioni e invio parziale

**Files:**
- Create: `crates/sender/src/region.rs`
- Modify: `crates/sender/src/tiles.rs`, `crates/sender/src/session.rs`, `crates/sender/src/lib.rs`

**Interfaces:**
- Produces (riesportati da `sender`):
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Rect { pub x: usize, pub y: usize, pub w: usize, pub h: usize }` con `fn full(width, height) -> Rect`, `fn union(self, other: Rect) -> Rect`, `fn expand_clamped(self, margin: usize, width: usize, height: usize) -> Rect`, `fn is_empty(self) -> bool`.
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Region { Nothing, Rect(Rect), Full }`.
  - `pub fn align_to_tiles(rect: Rect, tile: usize, width: usize, height: usize) -> Rect` — allarga ai bordi della griglia e limita all'immagine.
  - `TileDiffer::diff_region(&mut self, frame: &Frame, rect: Rect) -> Vec<protocol::Tile>` — solo le tile che intersecano `rect`.
  - `Session::needs_full(&self) -> bool` — vero prima del primo invio e dopo `request_keyframe` finché non arriva un invio `Full`.
  - `Session::send<W: Write>(&mut self, frame: &Frame, rotation: Rotation, region: Region, out: &mut W) -> io::Result<()>`. Stesse regole di `tick` (Hello, Geometry più keyframe quando cambia, `FrameEnd`, flush) più queste:
    - `Nothing` → solo `FrameEnd`;
    - `Rect(r)` → `diff_region`;
    - un `Rect` mentre `needs_full()` o con geometria cambiata viene trattato come `Full`.
  - `request_keyframe` ora imposta un flag (consumato dal prossimo `Full`). `tick` diventa `send(capture, rotation, Region::Full)` e i test esistenti restano invariati.

- [ ] **Step 1: Test che falliscono:**
  - in `region.rs`:
    - `rect_union` (`{10,10,5,5} ∪ {0,20,5,5} = {0,10,15,15}`);
    - `rect_expand_clamped` (`{500,600,10,10}` margine 96 su 1860×2480 → `{404,504,202,202}`; `{5,5,1,1}` → `{0,0,102,102}`);
    - `align_expands_to_tile_grid_and_clamps` (`{70,70,10,10}` → `{64,64,64,64}`; `{1850,2470,100,100}` → `{1792,2432,68,48}`).
  - in `tiles.rs`: `diff_region_only_reports_tiles_in_rect`. Frame Kindle già diffato, poi pixel cambiati in (100,200) e (1000,1000). `diff_region({0,0,300,300})` → una tile `(64,192)`. Poi `diff_region({960,960,64,64})` → una tile `(960,960)`.
  - in `session.rs` (StaticSource 128×64 esistente):
    - `send_nothing_is_heartbeat_only` (dopo il primo invio → `[FrameEnd{1}]`);
    - `needs_full_until_first_send_and_after_keyframe_request`;
    - `region_send_while_full_needed_is_treated_as_full` (sessione nuova, `Rect({0,0,1,1})` → `Hello, Geometry, Tile, Tile, FrameEnd{0}`).
- [ ] **Step 2:** `./cargo.sh test -p sender` → FAIL.
- [ ] **Step 3:** implementa `region.rs`, `diff_region` e `align_to_tiles` (in `tiles.rs`), `send` e `needs_full` (in `session.rs`).
- [ ] **Step 4:** `./cargo.sh test -p sender` → tutti PASS (15 esistenti + 7 nuovi); `./cargo.sh test --workspace` verde; `./build-kindle.sh -p sender` → `Finished`.
- [ ] **Step 5:** `git commit -m "feat(sender): region rects, diff by region and partial sends"`.

---

### Task 2: `kindle-daemon` — crate, mappatura penna ed eventi

**Files:**
- Create: `crates/kindle-daemon/Cargo.toml`, `crates/kindle-daemon/src/lib.rs`, `crates/kindle-daemon/src/mapping.rs`, `crates/kindle-daemon/src/pen.rs`
- Modify: `Cargo.toml` (members)

**Interfaces:**
- Produces:
  - `mapping`: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct PenRanges { pub max_x: i32, pub max_y: i32 }`; `pub fn pen_to_screen(raw: (i32, i32), ranges: PenRanges, rotate: u32, width: usize, height: usize) -> (usize, usize)` — formule della tabella nei Global Constraints, rotazione `rotate & 3`, risultato limitato a `0..w-1 × 0..h-1`; `pub fn raw_box_to_rect(min: (i32, i32), max: (i32, i32), ranges, rotate, width, height) -> sender::Rect` — mappa i due angoli e prende min/max.
  - `pen`: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct InputEvent { pub kind: u16, pub code: u16, pub value: i32 }`; `pub fn parse_events(buf: &[u8]) -> Vec<InputEvent>` — record di `size_of::<libc::input_event>()` byte, coda incompleta ignorata; `pub fn encode_event(ev: InputEvent) -> Vec<u8>` (per i test e per la fake pen del Task 5); `#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub struct PenState { pub near: bool, pub touching: bool, pub raw: (i32, i32) }`; `pub struct PenTracker` con `fn new() -> PenTracker`, `fn feed(&mut self, ev: InputEvent)`, `fn state(&self) -> PenState`, `fn take_raw_box(&mut self) -> Option<((i32, i32), (i32, i32))>` (min e max delle posizioni grezze viste a ogni `SYN_REPORT` con penna vicina, dall'ultima chiamata).
  - Codici: `EV_SYN 0 / SYN_REPORT 0`, `EV_KEY 1` (`BTN_TOOL_PEN 320`, `BTN_TOUCH 330`), `EV_ABS 3` (`ABS_X 0`, `ABS_Y 1`). Gli altri codici si ignorano. Lo stato si applica al `SYN_REPORT`.

- [ ] **Step 1:** crea il crate (lib + bin vuoto), aggiungilo ai members, `./cargo.sh add -p kindle-daemon libc clap --features clap/derive` e dipendenze path su `protocol` e `sender`.
- [ ] **Step 2: Test che falliscono** (valori misurati in T4/T6/T6b, `PenRanges { max_x: 15624, max_y: 20832 }`):
  - `portrait_maps_raw_to_pixels`: rotate 3, 1860×2480: `(136,205)` → `(16,24)`, `(7812,10416)` → `(930,1240)`.
  - `flipped_portrait_inverts_both_axes`: rotate 1: `(15405,20591)` → `(26,28)`, `(296,371)` → `(1824,2435)`.
  - `landscape_swaps_axes`: rotate 2, 2480×1860: `(99,20481)` → `(41,11)`, `(160,0)` → `(2479,19)`, `(15356,20391)` → `(52,1828)`.
  - `pen_mapping_is_clamped_for_every_rotation` (Review Focus 2): per rotate 0..=7, raw `(-50,-50)`, `(0,0)`, `(15624,20832)`, `(99999,99999)` → sempre dentro `w×h` della geometria (1860×2480 per rotate pari a 1 o 3, 2480×1860 altrimenti).
  - `raw_box_maps_to_screen_rect`: rotate 2, box `(99,20391)..(15356,20481)` → `Rect { x: 41, y: 11, w: 12, h: 1818 }` (pixel estremi inclusi).
  - `tracker_reports_position_on_syn` (eventi: tool pen 1, X 1000, Y 2000, SYN → `state() == {near: true, touching: false, raw: (1000,2000)}`).
  - `tracker_box_covers_moves_since_last_take` (due SYN con (1000,2000) e (1200,1900) → box `(1000,1900)..(1200,2000)`; seconda chiamata → `None`).
  - `tracker_ignores_moves_while_far` (tool pen 0 → nessun box).
  - `parse_events_ignores_trailing_partial_event` (Review Focus 5): due eventi codificati più 5 byte casuali → 2 eventi.
- [ ] **Step 3:** `./cargo.sh test -p kindle-daemon` → FAIL.
- [ ] **Step 4:** implementa `mapping.rs` e `pen.rs`.
- [ ] **Step 5:** `./cargo.sh test -p kindle-daemon` → 9 PASS; `./build-kindle.sh --release -p kindle-daemon` → `Finished`.
- [ ] **Step 6:** `git commit -m "feat(kindle-daemon): pen-to-screen mapping and evdev tracking"`.

---

### Task 3: `kindle-daemon` — framebuffer

**Files:**
- Create: `crates/kindle-daemon/src/fb.rs`

**Interfaces:**
- Consumes: `sender::{Frame, Rect}`.
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct FbGeometry { pub width: usize, pub height: usize, pub stride: usize, pub yoffset: usize, pub virtual_height: usize, pub rotate: u32 }`.
  - `pub fn copy_rect(src: &[u8], geo: &FbGeometry, dst: &mut Frame, rect: Rect)`:
    - copia riga per riga (`copy_from_slice`, mai lettura a parole: report R2);
    - parte dalla riga sorgente `geo.yoffset + y`;
    - limita `rect` a `geo.width × geo.height` e non legge oltre `src.len()`;
    - `dst` ha `width/height/stride` uguali a `geo`.
  - `pub struct FbDevice`:
    - `fn open(path: &Path) -> io::Result<FbDevice>`;
    - `fn geometry(&self) -> FbGeometry`;
    - `fn refresh(&mut self) -> io::Result<FbGeometry>`: rilegge `FBIOGET_VSCREENINFO` e lo stride, e rimappa se `stride * virtual_height` cambia;
    - `fn copy_into(&self, dst: &mut Frame, rect: Rect)`.

    Dettagli di implementazione:
    - `FBIOGET_VSCREENINFO = 0x4600` su una `#[repr(C)]` di 40 `u32` (layout di `linux/fb.h`): `xres` indice 0, `yres` 1, `yres_virtual` 3, `yoffset` 5, `bits_per_pixel` 6, `rotate` 34.
    - Lo stride si legge da `/sys/class/graphics/fb0/stride`.
    - Il mapping è `mmap(PROT_READ, MAP_SHARED)` di `stride * yres_virtual` byte.
    - `bits_per_pixel != 8` → errore `InvalidData`.

- [ ] **Step 1: Test che falliscono** (sorgente sintetica in RAM, nessun dispositivo):
  - `copy_rect_copies_rows_with_stride` (geo 4×3 stride 6, sorgente con valori 0..18 → `dst` con le righe giuste nella parte visibile, padding di `dst` intatto).
  - `copy_rect_respects_yoffset` (yoffset 3 → copia dalla seconda metà).
  - `copy_rect_never_reads_past_source` (Review Focus 1: sorgente più corta del necessario e rect oltre i bordi → nessun panic, copiate solo le righe disponibili).
- [ ] **Step 2:** `./cargo.sh test -p kindle-daemon fb` → FAIL.
- [ ] **Step 3:** implementa `fb.rs`.
- [ ] **Step 4:** `./cargo.sh test -p kindle-daemon` → 12 PASS; `./build-kindle.sh --release -p kindle-daemon` → `Finished`.
- [ ] **Step 5:** `git commit -m "feat(kindle-daemon): read-only framebuffer access"`.

---

### Task 4: `kindle-daemon` — scheduler

**Files:**
- Create: `crates/kindle-daemon/src/scheduler.rs`

**Interfaces:**
- Consumes: `sender::Rect`.
- Produces:
  - `#[derive(Clone, Copy, Debug)] pub struct SchedulerConfig { pub active_interval: Duration, pub full_interval_active: Duration, pub full_interval_idle: Duration, pub active_hold: Duration, pub margin: usize }` con `Default` = valori dei Global Constraints (33 ms, 500 ms, 1000 ms, 2 s, 96).
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Plan { Full, Window(Rect), Nothing }`.
  - `pub struct Scheduler`; `fn new(cfg: SchedulerConfig) -> Scheduler`; `fn plan(&mut self, now: Instant, pen_near: bool, pen_rect: Option<Rect>, need_full: bool, width: usize, height: usize) -> Plan`; `fn next_deadline(&self, now: Instant) -> Instant`.

Regole:
- **Attivo** se `pen_near` o se dall'ultima penna vicina o in movimento sono passati meno di `active_hold`.
- **`Full`** se `need_full`, al primo `plan`, o se dall'ultimo `Full` è passato `full_interval_active` (da attivo) o `full_interval_idle` (a riposo).
- **`Window(r)`** da attivo:
  - `r` = unione della finestra precedente e di `pen_rect` allargato di `margin` (limitato all'immagine);
  - senza movimento si ripete la finestra precedente, perché l'inchiostro può arrivare in ritardo;
  - la finestra si azzera quando si torna a riposo.
- **`Nothing`** altrimenti.
- **`next_deadline`**: `now + active_interval` da attivo, `last_full + full_interval_idle` a riposo.

- [ ] **Step 1: Test che falliscono** (istanti costruiti da un `Instant` base più offset):
  - `first_plan_is_full`.
  - `idle_without_pen_scans_full_every_second` (t0 `Full`, t0+500 ms `Nothing`, t0+1000 ms `Full`; `next_deadline(t0+10 ms) == t0+1000 ms`).
  - `pen_movement_scans_window_with_margin` (dopo un `Full`, `pen_rect {500,600,10,10}` → `Window({404,504,202,202})`).
  - `window_without_new_movement_repeats_last_window`.
  - `active_mode_ticks_at_30hz_and_full_every_500ms` (`next_deadline(t) == t+33 ms`; un `Full` 500 ms dopo il precedente).
  - `stays_active_for_hold_after_pen_leaves` (penna lontana a t; t+1900 ms → `Window`; t+2100 ms → non `Window`).
  - `need_full_forces_full`.
- [ ] **Step 2:** `./cargo.sh test -p kindle-daemon scheduler` → FAIL.
- [ ] **Step 3:** implementa `scheduler.rs`.
- [ ] **Step 4:** `./cargo.sh test -p kindle-daemon` → 19 PASS.
- [ ] **Step 5:** `git commit -m "feat(kindle-daemon): pen-driven scan scheduler"`.

---

### Task 5: `kindle-daemon` — ciclo principale e binario

**Files:**
- Create: `crates/kindle-daemon/src/daemon.rs`, `crates/kindle-daemon/src/device.rs`, `crates/kindle-daemon/tests/daemon.rs`
- Modify: `crates/kindle-daemon/src/main.rs`, `crates/kindle-daemon/src/lib.rs`

**Interfaces:**
- Consumes: Task 1–4; `sender::{Commands, Session, Frame, Region, Rect, align_to_tiles}`.
- Produces:
  - `pub trait Screen { fn refresh(&mut self) -> io::Result<FbGeometry>; fn copy_into(&self, dst: &mut Frame, rect: Rect); }` (implementato da `FbDevice`).
  - `pub trait PenInput { fn wait(&mut self, timeout: Duration) -> io::Result<()>; fn drain(&mut self, tracker: &mut PenTracker) -> io::Result<()>; }` — `wait` ritorna prima se ci sono eventi.
  - `pub struct DaemonConfig { pub tile: usize, pub sched: SchedulerConfig, pub ranges: PenRanges, pub max_frames: Option<u64> }`.
  - `pub fn run_daemon<S: Screen, P: PenInput, W: Write>(screen: &mut S, pen: &mut P, out: W, commands: &Commands, cfg: &DaemonConfig) -> io::Result<()>`.
  - `device`: `pub struct EvdevPen` (`fn open(path: &Path) -> io::Result<EvdevPen>` con `O_RDONLY | O_NONBLOCK`; `fn ranges(&self) -> io::Result<PenRanges>` via `EVIOCGABS` per `ABS_X` e `ABS_Y`, come in `tests/t7-absinfo`); `wait` = `libc::poll`; `drain` = lettura fino a `EAGAIN` più `parse_events`.
  - Binario: `kindle-daemon [--tile 64] [--max-frames N] [--fb /dev/fb0] [--pen /dev/input/stylus] [--probe]`. Con `--probe` stampa su stdout geometria e range penna ed esce. Codice 0 anche per broken pipe, come `fake-kindle`.

Ciclo di `run_daemon`:
1. `refresh`, poi `Frame` della geometria.
2. Ripete fino a `max_frames`:
   - esce con `Ok` se `commands.closed`;
   - se `commands.keyframe` era impostato (swap) → `request_keyframe`;
   - `pen.wait(next_deadline − now)`, poi `drain`;
   - `pen_rect` = `raw_box_to_rect` del `take_raw_box`;
   - chiama `plan`.
3. In base al piano:
   - **`Full`**: `refresh`; se la geometria (dimensioni, stride o rotate) cambia, nuovo `Frame`; `copy_into` dell'intero schermo; `send(Region::Full)`.
   - **`Window(r)`**: `a = align_to_tiles(r, …)`, `copy_into(a)`, `send(Region::Rect(a))`.
   - **`Nothing`**: `send(Region::Nothing)`.
4. Rotazione inviata sempre `Rotation::R0`.

- [ ] **Step 1: Test che falliscono** (`tests/daemon.rs`, con `FakeScreen` = buffer in RAM con geometria modificabile e `FakePen` = eventi programmati da `encode_event`; `SchedulerConfig` con intervalli brevi, decodifica dell'output con `protocol::read_message`):
  - `daemon_sends_keyframe_then_heartbeats` (`max_frames: Some(3)`, nessuna penna → `Hello`, `Geometry{1860,2480,R0}`, keyframe da 1860×2480 pixel, 3 `FrameEnd`).
  - `pen_movement_sends_only_window_tiles` (`full_interval_*` 10 s; dopo il primo frame la penna si avvicina in raw `(4200,5040)` → pixel (500,600) in rotate 3, e lo schermo cambia in (510,610) e in (1500,2000) → tra il secondo e il terzo `FrameEnd` solo la tile `(448,576)`, mai `(1472,1984)`).
  - `geometry_change_sends_new_geometry_and_keyframe` (Review Focus 1: al secondo `refresh` FakeScreen passa a 2480×1860 stride 2480 rotate 2 → `Geometry{2480,1860,R0}` seguita da tile che coprono 2480×1860).
  - `daemon_exits_when_commands_closed` (Review Focus 4: `closed` già vero → ritorna `Ok` entro 100 ms).
  - `heartbeat_at_least_every_second` (nessuna penna, config di default, `max_frames: Some(4)`; il writer registra l'istante di ogni `flush`, una per invio → nessun intervallo tra flush consecutivi oltre 1100 ms).
- [ ] **Step 2:** `./cargo.sh test -p kindle-daemon --test daemon` → FAIL.
- [ ] **Step 3:** implementa `daemon.rs`, `device.rs` e `main.rs` (clap; `BufWriter` su stdout; `sender::spawn_command_reader(io::stdin())`).
- [ ] **Step 4:** `./cargo.sh test -p kindle-daemon` → 24 PASS; `./build-kindle.sh --release -p kindle-daemon` → `Finished`, binario ARM statico.
- [ ] **Step 5: Verifica sul Kindle** (sola lettura, binario in `/tmp`):
  - `ssh … 'cat > /tmp/kindle-daemon && chmod +x /tmp/kindle-daemon && /tmp/kindle-daemon --probe' < target/armv7-unknown-linux-musleabihf/release/kindle-daemon` → geometria coerente con la rotazione attuale (tabella dei Global Constraints) e range `15624 / 20832`;
  - `ssh … '/tmp/kindle-daemon --max-frames 60' | wc -c` → più di 0 byte, codice di uscita 0.
- [ ] **Step 6:** `git commit -m "feat(kindle-daemon): main loop, devices and binary"`.

---

### Task 6: `pc-client` — modalità `--kindle` e irrobustimenti per ssh

**Files:**
- Create: `crates/pc-client/src/kindle.rs`, `crates/pc-client/tests/kindle.rs`
- Modify: `crates/pc-client/src/main.rs`, `crates/pc-client/src/connection.rs`, `crates/pc-client/src/lib.rs`, `crates/pc-client/tests/connection.rs`

**Interfaces:**
- Produces:
  - `pub fn shell_quote(s: &str) -> String` — apici singoli, `'` → `'\''`.
  - `#[derive(Clone, Debug)] pub struct KindleTarget { pub host: String, pub port: u16, pub identity: Option<PathBuf>, pub known_hosts: PathBuf, pub daemon: PathBuf }`.
  - `pub fn kindle_command(t: &KindleTarget) -> Vec<String>`. Restituisce `["sh", "-c", script]` con `script` = `<ssh> <deploy> < <daemon> && exec <ssh> 'exec /tmp/kindle-daemon'`, dove:
    - `<ssh>` = `ssh -p PORT [-i ID -o IdentitiesOnly=yes]` più le opzioni dei Global Constraints più `HOST`;
    - `<deploy>` = `'cat > /tmp/kindle-daemon.new && chmod +x /tmp/kindle-daemon.new && mv /tmp/kindle-daemon.new /tmp/kindle-daemon'`;
    - ogni argomento passa da `shell_quote`.
  - CLI:
    - `pc-client [--crop …] (--kindle HOST [--port 2022] [--identity FILE] [--known-hosts kindle-setup/known_hosts] [--daemon target/armv7-unknown-linux-musleabihf/release/kindle-daemon] | -- COMANDO…)`;
    - `--kindle` e il comando sono mutuamente esclusivi, ed è obbligatorio uno dei due;
    - se il file `--daemon` non esiste, il client esce subito con errore.
  - `connection.rs`:
    1. Se `Hello` non è mai arrivato e il comando è uscito: motivo `"il comando è terminato prima di rispondere (codice N)"`, oppure `"il comando è stato terminato da un segnale prima di rispondere"`. Il motivo del watchdog resta prioritario.
    2. Al massimo un `RequestKeyframe` (e una riga su stderr) al secondo.
    3. Il contatore dei tentativi si azzera al primo `FrameEnd`, non più a `Hello`.

- [ ] **Step 1: Test che falliscono:**
  - `tests/kindle.rs`:
    - `shell_quote_escapes_single_quotes` (`"a'b"` → `"'a'\\''b'"`);
    - `kindle_command_has_batchmode_keepalive_and_known_hosts`;
    - `kindle_command_quotes_paths_with_spaces`;
    - `kindle_command_runs_deploy_then_daemon_with_fake_ssh`: in `CARGO_TARGET_TMPDIR` un finto `ssh`, cioè uno script che accoda i suoi argomenti a un log e copia stdin in un file se l'ultimo argomento contiene `cat >`; si esegue il comando con `PATH` che lo antepone. Risultato atteso: due chiamate nel log, la prima con lo stdin uguale al file `daemon`, la seconda con `exec /tmp/kindle-daemon`.
  - `tests/connection.rs`:
    - `command_exiting_before_hello_reports_exit_code` (Review Focus 3: `sh -c "exit 255"` → reason contiene `"codice 255"`);
    - `bad_tiles_request_keyframe_at_most_once_per_second`: fixture con Hello, Geometry 128×64 e 50 tile fuori dai bordi; comando `sh -c "cat F; cat > OUT"` con `Timeouts { stall: 300 ms, .. }`. Atteso: OUT decodifica a esattamente un `RequestKeyframe`;
    - `attempts_keep_growing_when_daemon_dies_after_hello` (Review Focus 3: fixture solo `Hello`, contatore di avvii come in `reconnects_after_disconnect` → in 2,5 s al massimo 3 avvii).
- [ ] **Step 2:** `./cargo.sh test -p pc-client` → i nuovi test FAIL.
- [ ] **Step 3:** implementa `kindle.rs`, la CLI in `main.rs` e le tre modifiche a `connection.rs`.
- [ ] **Step 4:** `./cargo.sh test --workspace` → tutto PASS; `./cargo.sh clippy --workspace --all-targets` senza warning.
- [ ] **Step 5:** `git commit -m "feat(pc-client): --kindle mode with ssh deploy; harden reconnects"`.

---

### Task 7: verifica end-to-end sul Kindle con l'utente

**Files:**
- Modify: `docs/report.md` (§7 risultati, §8 roadmap)

- [ ] **Step 1:** `./build-kindle.sh --release -p kindle-daemon` e `./cargo.sh build --release -p pc-client` → `Finished`.
- [ ] **Step 2 (utente):** `./target/release/pc-client --kindle root@192.168.1.161` con il Notebook aperto. Controlli, un passo alla volta:
  - la finestra mostra lo schermo vero entro circa 2 s;
  - scrivendo, i tratti compaiono **mentre** si scrive;
  - girando pagina, la nuova pagina compare entro circa 1 s;
  - Kindle capovolto: l'immagine resta dritta e i tratti compaiono dove si scrive;
  - PDF in orizzontale: la finestra passa a 2480×1860 e i tratti compaiono dove si scrive.
- [ ] **Step 3 (io, sola lettura):** durante la scrittura, `ssh … 'top -b -n 1 | head -15'` → carico CPU di `kindle-daemon` annotato come base per R3.
- [ ] **Step 4 (utente):** standby e risveglio del Kindle → il client mostra "disconnesso" e poi si riconnette da solo.
- [ ] **Step 5 (utente, poi io):** chiusura della finestra → entro 5 s `ssh … 'ps | grep kindle-daemon | grep -v grep'` non mostra nulla (Review Focus 4).
- [ ] **Step 6:** aggiorna `docs/report.md` (§7: risultati e carico CPU; §8: Fase 1 completata) e `git commit -m "docs: phase 1 results on the device"`.

---

## Fuori da questo piano (Fase 2)

Tuning di tile, codec, frequenze e batteria; misura del ritardo tratto → framebuffer (R9); pausa manuale; punti minori rimandati in Fase 0 (keyframe mostrati a metà, ridisegno 30 Hz di un'immagine ferma, limiti di dimensione su Geometry/Tile, `--tile 0`).
