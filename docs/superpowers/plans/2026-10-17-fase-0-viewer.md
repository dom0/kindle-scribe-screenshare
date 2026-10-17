# Fase 0 — Protocollo, Kindle finto e viewer: piano di implementazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** sul PC, senza Kindle, una finestra nativa "Kindle Scribe" che mostra in tempo reale uno schermo Kindle simulato, ricevuto a tile tramite il protocollo definitivo, con rotazione e riconnessione automatica.

**Architecture:** workspace Cargo con quattro crate. `protocol` (messaggi e formato binario) e `sender` (copia del frame → diff a tile → invio) sono codice "lato Kindle" in Rust puro, riusato in Fase 1 dal demone vero. `fake-kindle` è un binario che disegna scenari in un framebuffer finto e parla il protocollo su stdout. `pc-client` lancia un comando (in Fase 0 `fake-kindle`, in Fase 1 `ssh … kindle-daemon`), legge i messaggi dal suo stdout e li mostra in una finestra eframe.

**Tech Stack:** Rust 1.99, edition 2024; `lz4_flex`, `xxhash-rust` (xxh3), `clap` (derive), `eframe`/`egui`.

**Spec:** `docs/report.md` — in particolare D7, D9, D10, D12, D13, D15 e §4 (architettura, protocollo).

## Global Constraints

- **Nessun file fuori dalla cartella del progetto.** Sul PC usare sempre `./cargo.sh …` (Task 1), mai `cargo` diretto: imposta `CARGO_HOME=<progetto>/.cache/cargo`. File temporanei dei test solo in `env!("CARGO_TARGET_TMPDIR")`, mai in `/tmp`.
- `protocol` e `sender` devono compilare per il Kindle: Rust puro, niente dipendenze C, niente API specifiche del PC. Verifica: `./build-kindle.sh -p protocol -p sender`.
- Geometria del Kindle simulato identica al dispositivo: **1860×2480 visibili, stride 1872, 8 bit grigio, 0 = nero, 255 = bianco** (report §4).
- Lo **stdout** di `fake-kindle` (e in futuro del demone) è riservato al protocollo; log e diagnostica solo su stderr.
- Dimensione tile predefinita **64**; frequenza predefinita del Kindle finto **30 Hz**.
- Finestra: titolo **"Kindle Scribe"**, app id **`kindle-screenshare`**, finestra normale del desktop (D15).
- Testi dell'interfaccia in italiano, esattamente come indicati nel Task 7.

## Review Focus

1. **Il processo remoto muore a metà messaggio** (Kindle in standby, WiFi che cade): il client passa a "disconnesso", **mantiene l'ultima immagine** e riprova. Test: `truncated_stream_keeps_last_frame` (Task 6).
2. **Il comando non parte** (percorso sbagliato, `ssh` assente, Kindle spento): niente panic, stato "disconnesso" con motivo e nuovi tentativi. Test: `missing_command_reports_disconnected` (Task 6).
3. **Tile malformata o prima della geometria** (demone di un'altra versione, bug): viene scartata senza panic e senza scrivere fuori dal buffer. Test: `tile_before_geometry_is_rejected`, `tile_out_of_bounds_is_rejected_and_ignored` (Task 5).
4. **Finestra ridotta a dimensione zero o minima**: nessun panic e nessun NaN nel calcolo del posizionamento. Test: `zero_sized_window_returns_none` (Task 5).
5. **Il client chiude o smette di leggere**: il mittente esce invece di girare a vuoto o restare appeso. Test: `exits_when_reader_goes_away` (Task 4).

---

### Task 1: Workspace, wrapper di build e crate `protocol`

**Files:**
- Create: `Cargo.toml` (workspace), `cargo.sh`, `crates/protocol/Cargo.toml`, `crates/protocol/src/lib.rs`
- Test: `crates/protocol/src/lib.rs` (modulo `tests`)

**Interfaces:**
- Produces (in `protocol`):
  - `pub const VERSION: u16 = 1;` e `pub const MAX_MESSAGE_LEN: u32 = 16 * 1024 * 1024;`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Rotation { R0, R90, R180, R270 }` — quarti di giro **in senso orario** da applicare per mostrare l'immagine dritta; `fn from_u8(v: u8) -> Option<Rotation>`, `fn as_u8(self) -> u8` (0..=3).
  - `#[derive(Clone, Debug, PartialEq, Eq)] pub struct Tile { pub x: u16, pub y: u16, pub w: u16, pub h: u16, pub pixels: Vec<u8> }` — `pixels` sono `w*h` byte grigi, riga per riga, senza stride.
  - `#[derive(Clone, Debug, PartialEq, Eq)] pub enum Message { Hello { version: u16 }, Geometry { width: u16, height: u16, rotation: Rotation }, Tile(Tile), FrameEnd { seq: u32 }, RequestKeyframe }`
  - `pub fn write_message<W: Write>(w: &mut W, msg: &Message) -> io::Result<()>` — non fa flush.
  - `pub fn read_message<R: Read>(r: &mut R) -> Result<Message, ProtocolError>`
  - `#[derive(Debug)] pub enum ProtocolError { Eof, Io(io::Error), TooLarge(u32), UnknownType(u8), Malformed(&'static str) }` con `Display` e `std::error::Error`.

**Formato sul filo** (tutto little-endian):
- Cornice: `len: u32` = byte che seguono (tipo + corpo), poi `type: u8`, poi corpo. `len > MAX_MESSAGE_LEN` → `TooLarge`.
- `0x01 Hello`: `version: u16` · `0x02 Geometry`: `width: u16, height: u16, rotation: u8` · `0x03 Tile`: `x: u16, y: u16, w: u16, h: u16, codec: u8, data` · `0x04 FrameEnd`: `seq: u32` · `0x10 RequestKeyframe`: corpo vuoto.
- Codec: `0` = raw (`data` = `w*h` byte), `1` = lz4 (`lz4_flex::compress_prepend_size`). In scrittura si prova lz4 e si usa solo se più piccolo del raw.
- `read_message`: EOF prima del primo byte della cornice → `Eof`; EOF dopo → `Io` con `UnexpectedEof`. `write_message` con `pixels.len() != w*h` → `io::ErrorKind::InvalidInput`.

- [ ] **Step 1: Inizializza repository e workspace**

`git init`. `Cargo.toml` alla radice: `[workspace]` con `resolver = "3"`, `members = ["crates/protocol"]` (gli altri crate si aggiungono nei loro task), `exclude = ["tests/t3-mmap"]`, e `[workspace.package]` con `edition = "2024"`, `version = "0.1.0"`, `publish = false`. `cargo.sh` (eseguibile):

```bash
#!/usr/bin/env bash
# Host cargo with CARGO_HOME inside the project: nothing is written to ~/.cargo.
set -euo pipefail
CARGO_HOME="$(cd "$(dirname "$0")" && pwd)/.cache/cargo" exec cargo "$@"
```

Crea `crates/protocol` (lib) ed esegui `./cargo.sh add -p protocol lz4_flex`.

- [ ] **Step 2: Scrivi i test che falliscono** (modulo `tests` in `lib.rs`)

- `roundtrip_all_messages`: per ciascuna variante (Hello{1}, Geometry{1860,2480,R270}, Tile 4×2 con pixel `[0,1,2,3,4,5,6,7]`, FrameEnd{42}, RequestKeyframe) `write_message` poi `read_message` restituisce un messaggio uguale.
- `white_tile_uses_lz4_and_is_small`: tile 64×64 tutta 255 → byte scritti `< 100` e byte del codec (offset 13) `== 1`.
- `noise_tile_falls_back_to_raw`: tile 64×64 con byte pseudo-casuali (xorshift32, seed 1) → codec `== 0`, roundtrip uguale.
- `clean_eof_at_boundary`: lettore vuoto → `Err(ProtocolError::Eof)`.
- `truncated_message_is_io_error`: tile codificata con gli ultimi 10 byte tagliati → `Err(Io(e))` con `e.kind() == UnexpectedEof`.
- `oversized_length_rejected`: byte `[0xFF, 0xFF, 0xFF, 0x7F]` → `Err(TooLarge(_))`.
- `unknown_type_rejected`: `[1, 0, 0, 0, 0x7E]` → `Err(UnknownType(0x7E))`.
- `tile_size_mismatch_rejected`: cornice Tile raw con `w=4, h=4` e 15 byte di dati → `Err(Malformed(_))`.
- `bad_rotation_rejected`: Geometry con rotation `7` → `Err(Malformed(_))`.

- [ ] **Step 3: Verifica che falliscano** — `./cargo.sh test -p protocol` → errori di compilazione o test FAIL.

- [ ] **Step 4: Implementa** tipi e funzioni dell'Interfaces block in `crates/protocol/src/lib.rs`.

- [ ] **Step 5: Verifica** — `./cargo.sh test -p protocol` → 9 test PASS; `./build-kindle.sh -p protocol` → `Finished`.

- [ ] **Step 6: Commit** — `git add Cargo.toml Cargo.lock cargo.sh crates/protocol .gitignore` (più `docs/`, `docker/`, `build-kindle.sh`, `kindle-setup/`, `tests/` come primo commit del progetto) e `git commit -m "feat(protocol): wire format for tiles, geometry and keyframes"`.

---

### Task 2: `sender` — frame e diff a tile

**Files:**
- Create: `crates/sender/Cargo.toml`, `crates/sender/src/lib.rs`, `crates/sender/src/frame.rs`, `crates/sender/src/tiles.rs`
- Modify: `Cargo.toml` (aggiungi `crates/sender` ai members)

**Interfaces:**
- Consumes: `protocol::Tile`.
- Produces (riesportati da `sender`):
  - `pub struct Frame { pub width: usize, pub height: usize, pub stride: usize, pub data: Vec<u8> }` con `data.len() == stride * height`; `fn new(width, height, stride, fill: u8) -> Frame` (assert `stride >= width`); `fn pixel_mut(&mut self, x: usize, y: usize) -> &mut u8`; `fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, value: u8)` (ritagliato ai bordi visibili).
  - `pub struct TileDiffer`; `fn new(width: usize, height: usize, tile: usize) -> TileDiffer`; `fn reset(&mut self)` (dimentica gli hash: il prossimo diff restituisce tutte le tile); `fn diff(&mut self, frame: &Frame) -> Vec<protocol::Tile>` (tile cambiate, in ordine riga per riga; tile di bordo parziali).

Approccio: per ogni tile copia le sue righe (solo la parte visibile, mai lo stride) in un buffer riutilizzato, calcola `xxh3_64` e confronta con l'hash salvato (`Vec<Option<u64>>`). Questo è lo schema "copia in RAM, poi hash" richiesto da R2.

- [ ] **Step 1:** `./cargo.sh add -p sender xxhash-rust --features xxh3` e `./cargo.sh add -p sender --path crates/protocol`.
- [ ] **Step 2: Test che falliscono** (in `tiles.rs`), tutti con `Frame::new(1860, 2480, 1872, 255)` e tile 64:
  - `first_diff_covers_frame_exactly`: 1170 tile (30×39); somma `w*h` = 1860×2480; ultima tile `x=1856, y=2432, w=4, h=48`.
  - `unchanged_frame_yields_nothing`: secondo `diff` → vuoto.
  - `single_pixel_change_yields_one_tile`: `*pixel_mut(100, 200) = 0` → una tile `x=64, y=192, w=64, h=64` con `pixels[8*64 + 36] == 0`.
  - `stride_padding_is_ignored`: `data[1865] = 0` (padding della riga 0) → vuoto.
  - `reset_forces_keyframe`: dopo `reset()` → di nuovo 1170 tile.
- [ ] **Step 3:** `./cargo.sh test -p sender` → FAIL.
- [ ] **Step 4:** implementa `Frame` in `frame.rs` e `TileDiffer` in `tiles.rs`.
- [ ] **Step 5:** `./cargo.sh test -p sender` → 5 PASS; `./build-kindle.sh -p sender` → `Finished`.
- [ ] **Step 6:** `git commit -m "feat(sender): frame buffer and tile differ"` (con i file del task).

---

### Task 3: `sender` — sessione e ciclo di invio

**Files:**
- Create: `crates/sender/src/session.rs`
- Modify: `crates/sender/src/lib.rs` (riesporta)

**Interfaces:**
- Consumes: `Frame`, `TileDiffer` (Task 2); `Message`, `Rotation`, `write_message`, `read_message`, `VERSION` (Task 1).
- Produces:
  - `pub trait FrameSource { fn capture(&mut self) -> &Frame; fn rotation(&self) -> Rotation; }` — la sorgente possiede il proprio buffer (il Kindle finto ci disegna, il demone vero ci copierà il framebuffer).
  - `pub struct Session`; `fn new(tile: usize) -> Session`; `fn request_keyframe(&mut self)`; `fn tick<W: Write>(&mut self, source: &mut dyn FrameSource, out: &mut W) -> io::Result<()>`.
  - `pub fn spawn_command_reader<R: Read + Send + 'static>(input: R) -> Arc<AtomicBool>` — thread che imposta il flag a ogni `RequestKeyframe` e termina su EOF o errore.
  - `pub struct RunConfig { pub tile: usize, pub fps: u32, pub max_frames: Option<u64> }`
  - `pub fn run<W: Write, R: Read + Send + 'static>(source: &mut dyn FrameSource, out: W, input: R, cfg: &RunConfig) -> io::Result<()>`

Semantica di `tick`: al primo tick `Hello { version: VERSION }`. Quando `(width, height, rotation)` differisce dall'ultima inviata: `Geometry` e poi un keyframe completo (`reset` del differ). Poi le tile cambiate, poi `FrameEnd { seq }` (`seq` parte da 0 e cresce di 1 a ogni tick), poi flush. `request_keyframe` fa `reset` prima del prossimo diff. `run`: avvia `spawn_command_reader`, ripete `tick` alla frequenza `fps` dormendo il tempo che resta, controlla il flag (swap a `false`) prima di ogni tick, termina con `Ok(())` dopo `max_frames` tick, e restituisce subito l'errore se la scrittura fallisce (client chiuso → broken pipe).

- [ ] **Step 1: Test che falliscono** (in `session.rs`) con una sorgente di test `StaticSource` (Frame 128×64, stride 130, bianca, rotazione modificabile) e output `Vec<u8>` decodificato con `read_message` fino a `Eof`:
  - `first_tick_sends_hello_geometry_keyframe_frameend`: `[Hello{1}, Geometry{128,64,R0}, Tile(x=0), Tile(x=64), FrameEnd{0}]`.
  - `second_tick_without_changes_sends_only_frameend`: `[FrameEnd{1}]`.
  - `rotation_change_resends_geometry_and_keyframe`: rotazione → R90 → `[Geometry{128,64,R90}, Tile, Tile, FrameEnd{..}]`.
  - `request_keyframe_resends_all_tiles`: `[Tile, Tile, FrameEnd{..}]`.
  - `command_reader_sets_flag`: input = `RequestKeyframe` codificato → flag `true` entro 1 s.
  - `run_stops_after_max_frames`: `fps: 1000, max_frames: Some(3)` → `Ok`, 3 `FrameEnd` nell'output.
  - `run_returns_error_on_broken_writer`: writer che restituisce sempre `BrokenPipe` → `Err` con `kind() == BrokenPipe`.
- [ ] **Step 2:** `./cargo.sh test -p sender` → i nuovi test FAIL.
- [ ] **Step 3:** implementa `session.rs`.
- [ ] **Step 4:** `./cargo.sh test -p sender` → 12 PASS; `./build-kindle.sh -p protocol -p sender` → `Finished`.
- [ ] **Step 5:** `git commit -m "feat(sender): session loop with keyframes and rotation"`.

---

### Task 4: `fake-kindle`

**Files:**
- Create: `crates/fake-kindle/Cargo.toml`, `crates/fake-kindle/src/main.rs`, `crates/fake-kindle/src/scenario.rs`, `crates/fake-kindle/tests/cli.rs`
- Modify: `Cargo.toml` (members)

**Interfaces:**
- Consumes: `sender::{Frame, FrameSource, RunConfig, run}`, `protocol::Rotation`.
- Produces: binario `fake-kindle [--scenario writing|pages|rotate] [--fps 30] [--tile 64] [--max-frames N]` (predefiniti: `writing`, 30, 64, nessun limite). Scrive il protocollo su stdout (bufferizzato) e legge i comandi da stdin; esce con codice 0 quando la sessione termina, anche per broken pipe.

Scenari (`scenario.rs`, `struct Scenario` che implementa `FrameSource`; Frame 1860×2480, stride 1872). Il tempo dello scenario avanza di **1/30 s per frame** a prescindere da `--fps`, che regola solo il ritmo reale: così i test girano veloci con `--fps 1000` e restano deterministici.
- `writing`: pagina bianca con righe grigie (valore 136, spesse 2 px, ogni 110 px a partire da y=120). Una "penna" scrive lungo le righe a 300 px/s, con un'ondulazione verticale di ±25 px a 3 Hz. Tra un frame e l'altro disegna un segmento continuo nero, spesso 4 px. Quando arriva in fondo alla pagina la pulisce e ricomincia.
- `pages`: ogni 3 s ridisegna l'intera pagina (righe e un blocco nero diverso per ogni pagina): serve a provare gli aggiornamenti completi.
- `rotate`: come `writing`, ma la rotazione alterna R0 ↔ R90 ogni 4 s.

- [ ] **Step 1:** `./cargo.sh add -p fake-kindle clap --features derive` e dipendenze path su `protocol` e `sender`.
- [ ] **Step 2: Test che falliscono** (`tests/cli.rs`, binario da `env!("CARGO_BIN_EXE_fake-kindle")`, stdout decodificato con `protocol::read_message`):
  - `emits_valid_stream`: `--max-frames 5 --fps 1000` → primo messaggio `Hello{1}`, poi `Geometry{1860,2480,R0}`; le tile prima del primo `FrameEnd` coprono 1860×2480 pixel; esattamente 5 `FrameEnd`; stato di uscita 0.
  - `writing_changes_some_tiles`: `--scenario writing --max-frames 60 --fps 1000` → dopo il keyframe almeno una tile in totale, e ogni gruppo tra due `FrameEnd` ha meno di 50 tile.
  - `rotate_scenario_sends_new_geometry`: `--scenario rotate --max-frames 150 --fps 1000` → compare un `Geometry` con `R90`.
  - `exits_when_reader_goes_away` (Review Focus 5): avvia senza `--max-frames`, legge `Hello`, chiude lo stdout del figlio → il processo termina entro 2 s (polling di `try_wait`).
- [ ] **Step 3:** `./cargo.sh test -p fake-kindle` → FAIL.
- [ ] **Step 4:** implementa `main.rs` (CLI → `RunConfig` → `run` su stdout/stdin; broken pipe → uscita 0) e `scenario.rs`.
- [ ] **Step 5:** `./cargo.sh test -p fake-kindle` → 4 PASS.
- [ ] **Step 6:** `git commit -m "feat(fake-kindle): simulated Kindle screen speaking the protocol"`.

---

### Task 5: `pc-client` — canvas e posizionamento

**Files:**
- Create: `crates/pc-client/Cargo.toml`, `crates/pc-client/src/lib.rs`, `crates/pc-client/src/canvas.rs`, `crates/pc-client/src/layout.rs`
- Modify: `Cargo.toml` (members)

**Interfaces:**
- Consumes: `protocol::{Message, Rotation, Tile}`.
- Produces:
  - `canvas`: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct DirtyRect { pub x: usize, pub y: usize, pub w: usize, pub h: usize }`; `pub struct Canvas { pub width: usize, pub height: usize, pub rotation: Rotation, pub pixels: Vec<u8>, pub generation: u64, /* dirty privato */ }`; `fn new() -> Canvas` (0×0, R0, generation 0); `fn apply(&mut self, msg: &Message) -> Result<(), CanvasError>`; `fn take_dirty(&mut self) -> Option<DirtyRect>`; `#[derive(Debug, PartialEq, Eq)] pub enum CanvasError { NoGeometry, OutOfBounds }`.
  - `layout`: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct Crop { pub x: usize, pub y: usize, pub w: usize, pub h: usize }`; `fn parse_crop(s: &str) -> Result<Crop, String>` (formato `X,Y,W,H`); `#[derive(Debug, PartialEq)] pub struct Placement { pub rect: egui::Rect, pub uv: [egui::Pos2; 4] }` (uv per gli angoli di destinazione nell'ordine alto-sx, alto-dx, basso-dx, basso-sx); `fn place(src_w: usize, src_h: usize, crop: Option<Crop>, rotation: Rotation, avail: egui::Rect) -> Option<Placement>`.

Regole di `Canvas::apply`:
- `Geometry` con dimensione nuova: rialloca tutto a 255, `generation += 1`, dirty = intero.
- `Geometry` con la stessa dimensione ma rotazione diversa: aggiorna la rotazione, `generation += 1`, pixel invariati.
- `Tile` prima di qualsiasi `Geometry` → `NoGeometry`. `Tile` che esce dai bordi → `OutOfBounds`, e non scrive nulla.
- `Tile` valida: copia i pixel; dirty = unione con il rettangolo della tile.
- Gli altri messaggi non fanno nulla.

Algoritmo di `place`:
1. Crop ritagliato ai bordi (con `None` si usa l'intera immagine) → rettangolo UV `u0..u1, v0..v1`.
2. Dimensione mostrata = quella del crop, scambiata per R90/R270. Scala = `min(avail.w/dw, avail.h/dh)`, rettangolo centrato in `avail`.
3. Angoli sorgente `S = [(u0,v0), (u1,v0), (u1,v1), (u0,v1)]`; per `k` quarti di giro orari, `uv[i] = S[(i + 4 - k) % 4]`.
4. `None` se `avail` ha larghezza o altezza ≤ 0, oppure se il crop è vuoto.

- [ ] **Step 1:** `./cargo.sh add -p pc-client eframe clap --features clap/derive` e dipendenza path su `protocol`.
- [ ] **Step 2: Test che falliscono:**
  - canvas: `geometry_allocates_white_canvas` (128×64 → `pixels.len() == 8192`, tutti 255, generation 1, dirty intero); `tile_writes_pixels_and_marks_dirty`; `dirty_is_union_and_cleared_on_take` (tile in (0,0) e (64,0) 64×64 → dirty `{0,0,128,64}`, poi `None`); `tile_before_geometry_is_rejected`; `tile_out_of_bounds_is_rejected_and_ignored` (tile in (100,0) 64×64 su canvas 128×64 → `OutOfBounds`, pixel invariati); `rotation_change_keeps_pixels_bumps_generation`.
  - layout: `fits_portrait_in_square_window_centered` (1860×2480, R0, avail 1000×1000 → rect `x 125..875, y 0..1000`); `r90_swaps_aspect` (→ larghezza 1000, altezza 750); `uv_permutation_for_r90` (uv `[(0,1),(0,0),(1,0),(1,1)]`); `crop_maps_to_uv_subrect` (crop `0,100,1860,2000` → `uv[0] == (0, 100/2480)`); `zero_sized_window_returns_none` (Review Focus 4: avail 0×0 e 0×500 → `None`); `parse_crop_valid_and_invalid` (`"0,0,10,10"` ok; `"1,2,3"`, `"a,b,c,d"`, `"0,0,0,10"` errore).
- [ ] **Step 3:** `./cargo.sh test -p pc-client` → FAIL.
- [ ] **Step 4:** implementa `canvas.rs` e `layout.rs`.
- [ ] **Step 5:** `./cargo.sh test -p pc-client` → 12 PASS.
- [ ] **Step 6:** `git commit -m "feat(pc-client): canvas model and rotated placement"`.

---

### Task 6: `pc-client` — connessione e riconnessione

**Files:**
- Create: `crates/pc-client/src/connection.rs`, `crates/pc-client/tests/connection.rs`

**Interfaces:**
- Consumes: `Canvas` (Task 5), `protocol::{read_message, write_message, Message, VERSION}`.
- Produces:
  - `#[derive(Clone, Debug)] pub enum Status { Connecting, Connected, Disconnected { retry_at: Instant, reason: String } }`
  - `pub struct Shared { pub canvas: Canvas, pub status: Status }`
  - `pub fn backoff(attempt: u32) -> Duration` — 0 → 500 ms, 1 → 1 s, 2 → 2 s, 3 → 4 s, da 4 in poi 5 s.
  - `pub struct Connection` (con `Drop`: ferma il thread, termina il figlio, fa join); `pub fn spawn(cmd: Vec<String>, shared: Arc<Mutex<Shared>>, notify: Box<dyn Fn() + Send>) -> Connection`.

Ciclo del thread:
1. `Connecting`. Avvia `cmd` con stdin e stdout in pipe e stderr ereditato.
2. Il primo messaggio deve essere `Hello { version: VERSION }`, altrimenti motivo `"versione protocollo incompatibile"`. Con `Hello` valido: `Connected`, e il contatore dei tentativi torna a 0.
3. Applica ogni messaggio al canvas. Su `CanvasError`: scrive un log su stderr e invia `RequestKeyframe` sullo stdin del figlio. Su `FrameEnd`: chiama `notify()`.
4. Su errore di avvio, `Eof` o errore di lettura: termina e attende il figlio, `Disconnected { retry_at: now + backoff(attempt), reason }`, `notify()`, attesa a passi di 50 ms controllando lo stop, poi riparte.
5. Il canvas **non** viene svuotato alla disconnessione.

- [ ] **Step 1: Test che falliscono** (`tests/connection.rs`). Le fixture sono flussi scritti con `write_message` in file sotto `env!("CARGO_TARGET_TMPDIR")`, letti con `cmd = ["sh", "-c", "cat <file>"]`; si attende lo stato con polling a 20 ms e timeout 3 s.
  - `connects_applies_and_reports_disconnect`: Hello, Geometry{128,64,R0}, tile 64×64 nera in (0,0), FrameEnd{0} → stato finale `Disconnected`; pixel (0,0) == 0 e (100,0) == 255; `notify` chiamata almeno una volta.
  - `truncated_stream_keeps_last_frame` (Review Focus 1): come sopra più una tile tagliata a metà → `Disconnected`, canvas con il contenuto del primo frame.
  - `missing_command_reports_disconnected` (Review Focus 2): `cmd = ["/nonexistent/kindle-daemon"]` → `Disconnected` entro 2 s con `reason` non vuoto.
  - `wrong_version_is_rejected`: fixture `Hello{99}` → `Disconnected`, `reason` contiene `"versione"`.
  - `reconnects_after_disconnect`: `sh -c "echo x >> <contatore>; cat <fixture>"` → entro 3 s il file contatore ha almeno 2 righe.
  - `drop_kills_child`: `sh -c "cat <fixture>; sleep 30"`, si attende `Connected`, poi `drop(connection)` → ritorna entro 1 s.
  - `backoff_sequence` (test unitario in `connection.rs`): valori di `backoff(0..=5)` come da Interfaces.
- [ ] **Step 2:** `./cargo.sh test -p pc-client` → i nuovi test FAIL.
- [ ] **Step 3:** implementa `connection.rs`.
- [ ] **Step 4:** `./cargo.sh test -p pc-client` → 19 PASS.
- [ ] **Step 5:** `git commit -m "feat(pc-client): child-process connection with reconnect"`.

---

### Task 7: `pc-client` — finestra e verifica end-to-end

**Files:**
- Create: `crates/pc-client/src/app.rs`, `crates/pc-client/src/main.rs`

**Interfaces:**
- Consumes: `Canvas`, `place`, `parse_crop`, `Crop`, `spawn`, `Shared`, `Status`.
- Produces: binario `pc-client [--crop X,Y,W,H] -- <COMANDO> [ARG…]` (comando obbligatorio; argomento trailing di clap).

Comportamento:
- **Finestra**: `eframe` con `ViewportBuilder` titolo `"Kindle Scribe"`, app id `"kindle-screenshare"`, dimensione iniziale 600×800; sfondo `#303030`.
- **`notify`** = `ctx.request_repaint()`.
- **Texture**:
  - quando `generation` cambia: `ctx.load_texture("kindle", …)` con l'intero canvas (grigio → `Color32::from_gray`) e `TextureOptions::LINEAR`;
  - altrimenti, per il `take_dirty()`, `TextureHandle::set_partial` della sola regione.
  - Il lock su `Shared` va tenuto solo per copiare i dati.
- **Disegno**: `place(…, ui.max_rect())` → `egui::Mesh::with_texture` con 4 vertici negli angoli di `rect` (ordine alto-sx, alto-dx, basso-dx, basso-sx), le `uv` di `Placement`, indici `[0,1,2, 0,2,3]` e colore bianco.
- **Overlay di stato** in alto a sinistra (testo bianco su nero semitrasparente):
  - `Connecting` → `"Connessione al Kindle…"`;
  - `Disconnected` → `"Kindle disconnesso — nuovo tentativo tra N s"`, con `N` = secondi mancanti arrotondati per eccesso, e sotto, più piccolo, il `reason`. In questo stato `request_repaint_after(250 ms)`;
  - `Connected` → nessun overlay.
- Alla chiusura della finestra la `Connection` viene distrutta, quindi il figlio termina.

- [ ] **Step 1:** implementa `app.rs` e `main.rs`; `./cargo.sh build --workspace` → `Finished` senza warning.
- [ ] **Step 2: Verifica manuale** — avvia `./cargo.sh run -p pc-client -- -- ./target/debug/fake-kindle --scenario writing` e controlla:
  - si apre la finestra "Kindle Scribe";
  - la scrittura compare progressivamente;
  - ridimensionando la finestra le proporzioni restano corrette.
- [ ] **Step 3: Verifica manuale** dei casi limite:
  - `--scenario rotate`: l'immagine ruota ogni 4 s;
  - `-- ./target/debug/fake-kindle --max-frames 150`: dopo circa 5 s compare `"Kindle disconnesso — nuovo tentativo tra 1 s"`, l'ultima immagine resta visibile, poi si riconnette con una pagina nuova;
  - `--crop 0,0,1860,1240`: mostra solo la metà superiore.
- [ ] **Step 4: Verifica con l'utente**:
  - in Meet, "Condividi schermo → Finestra", la finestra "Kindle Scribe" è selezionabile e il contenuto arriva ai partecipanti;
  - l'utente conferma.
- [ ] **Step 5:** `git commit -m "feat(pc-client): viewer window with status overlay"`.

---

## Fuori da questo piano (Fase 1)

Demone vero (`crates/kindle-daemon`: copia del framebuffer via `mmap`, evdev della penna, scheduler guidato dalla penna, `EVIOCGABS`), test T6/T7, avvio via `ssh` con deploy del binario, pausa manuale (opzionale).
