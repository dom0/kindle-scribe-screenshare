# Kindle Scribe → PC: mirroring dello schermo per lavagna in call

*Report di valutazione e decisioni — 17 ottobre 2026 (aggiornato a fine giornata con setup e test T1–T4 sul dispositivo)*

Legenda: **[fonte]** = informazione verificata su fonte esterna (link in fondo) · **[misurato]** = verificato con un test sul dispositivo (dati in `tests/`) · **[ipotesi]** = valutazione/inferenza non verificata.

---

## 1. Obiettivo

Usare la **Kindle Scribe (1ª gen, 2022)** come sostituto di Xournal++ + tavoletta Wacom:

- si scrive sul Kindle con l'**app Notebook nativa** → il file resta salvato sul Kindle (sync e condivisione Amazon invariati);
- il PC Linux **mostra in tempo reale lo schermo del Kindle** (direzione Kindle → PC, come scrcpy) in una **finestra di un'app nativa**: la si guarda in locale e in call si condivide quella finestra come qualsiasi altra.

Fuori scope (per ora): usare il Kindle come tavoletta per app desktop; mostrare il desktop del PC sul Kindle; webcam virtuale; privacy automatica (es. pausa quando si esce dal quaderno); impedire lo standby del Kindle; reti diverse dalla LAN/WiFi di casa.

## 2. Stato del dispositivo e prerequisiti

### Accesso al dispositivo
- Il Kindle ha già una shell root; come ottenerla esula da questo progetto e non è documentato qui.
- Testato sul firmware **5.19.3**.
- Preferenza dell'utente: **niente elementi extra in libreria** oltre al minimo indispensabile.
- Accesso SSH via **WiFi**, porta **2022**, utente `root`, autenticazione a **chiave** **[misurato]**. Il server SSH va avviato a mano dopo ogni riavvio.
- Indirizzo del Kindle via DHCP (può cambiare). In standby il Kindle spegne il WiFi; il server SSH usato ha un'opzione per restare raggiungibile, che costa batteria: l'utente l'ha attivata.

### Ambiente PC
- Linux, desktop Wayland/COSMIC; Docker disponibile senza sudo.
- **Vincolo**: nessun file fuori dalla cartella del progetto (niente rustup/cargo globali per il lato Kindle).

## 3. Decisioni prese

| # | Decisione | Motivazione |
|---|-----------|-------------|
| D1 | Direzione **Kindle → PC** (non PC → Kindle) | Il caso d'uso è mostrare in call ciò che si scrive sul Kindle |
| D2 | Si usa l'**app Notebook nativa**, nessuna app di disegno custom | File salvato e condivisibile nativamente; zero lavoro sull'UI di disegno |
| D3 | Cattura via **framebuffer** (`/dev/fb0`) — **confermata da T2** | I tratti compaiono nel framebuffer mentre si scrive **[misurato]** |
| D4 | **Scansione a tile guidata dalla penna** | Non dipende da hook o internals Amazon; T3 conferma che la scansione completa ad alta frequenza costerebbe troppo |
| D5 | ~~Uscita a 30 fps costanti~~ → il viewer **ridisegna quando arrivano aggiornamenti**; target di aggiornamento della zona penna **30 Hz** | Con una finestra nativa non serve un flusso a fps costante: è l'app di call a campionare la finestra |
| D6 | Sviluppo **PC-first** con un "Kindle finto" | Protocollo e viewer sviluppabili senza dispositivo |
| D7 | **Uscita PC = finestra di un'app nativa con canvas** (niente `v4l2loopback`) | Si vede in locale e si condivide come finestra standard; una dipendenza di sistema in meno |
| D8 | **Demone Kindle in Rust**, compilato in **Docker** | Immagine ufficiale `rust:1.99-slim` + target `armv7-unknown-linux-musleabihf` (binario statico) + linker `rust-lld`; script `./build-kindle.sh`; cache di Cargo in `.cache/cargo/` del progetto. Verificato: binario ARM statico funzionante sul Kindle **[misurato]** |
| D9 | **Il demone lo avvia e lo ferma il client PC via SSH** | Nessun elemento in più in libreria oltre al server SSH |
| D10 | **Il flusso passa dentro la connessione SSH**: il client lancia il demone con `ssh … kindle-daemon` e comunica via stdin/stdout; niente porta TCP aperta sul Kindle *(scelta del builder)* | Cifrato e autenticato senza lavoro in più; chiudendo il client il demone termina da solo; il traffico delle tile è piccolo, il costo di cifratura sul Kindle è trascurabile **[ipotesi]** |
| D11 | **Nessuna funzione privacy automatica**: si condivide sempre tutto il framebuffer | Scelta dell'utente; evita di dipendere dagli internals Amazon per sapere quale app è in primo piano |
| D12 | **Il Kindle può andare in standby**; il demone **non** blocca lo standby (niente wake lock) | Scelta dell'utente. Il client deve riconnettersi da solo al risveglio |
| D13 | **Supporto alla rotazione**: verticale dritto e capovolto (quaderni) e orizzontale (PDF/libri annotati) | Scelta dell'utente. Nei quaderni il Kindle ruota solo di 180° e il framebuffer resta dritto (T6); l'orizzontale serve per annotare PDF e va misurato (T6b). Il demone rileva la rotazione, corregge le coordinate penna e la comunica al viewer quando l'immagine va ruotata |
| D14 | Uso **solo su LAN/WiFi** fidata (casa); niente reti ospiti/aziendali | Scelta dell'utente: il WiFi basta, USB networking (O7) resta opzionale |
| D15 | Il viewer è una **finestra normale** del desktop; la si condivide in Meet (o altro) come qualsiasi finestra | Scelta dell'utente: il modo di condivisione è ininfluente |
| D16 | **Il client copia il demone in `/tmp` del Kindle a ogni avvio** (via ssh) e poi lo esegue | Scelta dell'utente: niente di permanente sul Kindle (`/tmp` è in RAM), gira sempre l'ultima versione; costo ~1 s all'avvio |
| D17 | **Puntatore laser**: con la penna vicina ma non a contatto, il viewer mostra un puntino rosso (#E53935, 9 px, bordo bianco) dove si trova la penna; sparisce al contatto, allontanando la penna, dopo 500 ms senza aggiornamenti o se il Kindle è disconnesso; sempre attivo | Scelta dell'utente, come il cursore della Wacom in Xournal++. Il demone invia la posizione a ogni ciclo (~30 Hz) con il nuovo messaggio `Pen` (protocollo v2) |
| D18 | **Sentinella dopo un tocco**: il demone legge anche `/dev/input/touch` (sola lettura); dopo un tocco campiona 1 riga su 16 ogni 20 ms per 2 s e al primo cambiamento fa una scansione completa, più un'altra 200 ms dopo | Scelta dell'utente invece di scansioni complete ravvicinate (≈15% contro ≈60% di un core durante lo scorrimento); misurata con T8 |
| D19 | **Keepalive**: il client manda `Ping` al demone a ogni `FrameEnd` (al massimo 1/s, protocollo v3); il demone esce da solo dopo **10 s** senza messaggi dal client, con un thread separato che scatta anche se un invio è bloccato | Evita demoni che scansionano per nessuno quando il PC sparisce senza chiudere la connessione. Verificato sul Kindle: senza ping esce in 10,6 s; con il client vero resta vivo; chiudendo il client esce |
| D20 | **App desktop**: barra dei menu (Kindle → Connetti/Disconnetti, Impostazioni…; Vista → Schermo intero; Aiuto → Informazioni) con lo stato a destra senza indirizzo; impostazioni di connessione in una finestra separata, salvate in `~/.config/kindle-screenshare/`; schermo intero del solo canvas (F11/Esc); errori ssh tradotti; `make install` e installer `.run` in `/usr/local` con `.desktop` e icona | Scelte dell'utente (menu, impostazioni, installer copiabile, schermo intero senza menu); design in `docs/superpowers/specs/2026-10-17-ui-installer-design.md` |
| D21 | **Batteria del Kindle nella barra di stato**: a destra di «Connesso», un'icona disegnata e la percentuale (`80%`), rossa a ≤ 15 %; niente sullo stato di ricarica. Il demone legge `capacity` e `status` da `/sys/class/power_supply` (prima voce `type=Battery` con `capacity` leggibile: `bd71827_bat`, non `bq256xx-battery`) all'avvio e ogni 30 s, e manda il messaggio `Battery` (protocollo v4) solo quando cambia; il viewer lo azzera a ogni riconnessione | Scelte dell'utente (posizione accanto a «Connesso», solo la percentuale, sempre l'icona della batteria). Lettura di file sysfs invece di `lipc-get-prop` (stesso valore, nessun processo avviato). L'icona è disegnata perché i font predefiniti di egui 0.37 non hanno emoji. `current_now` (consumo istantaneo) resta per l'HUD diagnostico; design in `docs/superpowers/specs/2026-11-22-batteria-design.md` |
| D22 | **HUD diagnostico (F12)**, stile MangoHud, in alto a sinistra sopra l'immagine, spento a ogni avvio: CPU del Kindle (totale e del demone), temperatura CPU, RAM; batteria (corrente, tensione, autonomia stimata, calo dall'avvio dell'app); WiFi (dBm); RTT, aggiornamenti/s, kB/s con grafico dell'ultimo minuto; tile per aggiornamento, compressione, tempo di copia del framebuffer; ritardo dal tocco della penna all'inchiostro sul Kindle. Protocollo v5: `WantStats` (client → demone), `Stats` ogni secondo solo mentre richiesto, `Ping` numerato con eco nella `Stats` per misurare l'RTT | Scelte dell'utente (overlay simile a MangoHud, «tutte info utili»). Il demone legge solo file di `/proc` e `/sys` e solo con l'HUD acceso. L'RTT senza risposta immediata (eco + tempo trattenuto) evita di far scrivere su stdout al thread dei comandi. Design in `docs/superpowers/specs/2026-11-22-hud-design.md` |

## 4. Architettura (fase 1)

```
┌────────────────── Kindle (root) ──────────────────┐      ┌──────────────── PC Linux ────────────────┐
│                                                   │      │                                          │
│  /dev/input/stylus ──► posizione penna            │      │  ricezione tile ──► frame locale         │
│  (anche sospesa) + prossimità + contatto          │      │         │                                │
│         │                                         │      │         ▼                                │
│         ▼                                         │ TCP  │  finestra nativa (canvas)                │
│  scheduler scansione:                             │ ───► │   rotazione, ritaglio, pausa/privacy     │
│   • finestra attorno alla penna @ 30 Hz           │ WiFi │         │                                │
│   • frame completo @ 1–2 Hz                       │ lz4  │         ▼                                │
│         │                                         │      │  condivisione finestra nella call        │
│         ▼                                         │      │                                          │
│  /dev/fb0 ──copia in RAM──► hash tile ──► tile    │      │  avvio/arresto demone via SSH            │
│                                   cambiate        │ ◄─── │                                          │
└───────────────────────────────────────────────────┘      └──────────────────────────────────────────┘
```

### Demone Kindle
- Rust, binario statico ARM (D8).
- **Penna**: leggere `/dev/input/stylus` (oggi `event2`, "WacomDigitizer"; usare sempre il link, il numero cambia tra dispositivi) **in sola lettura, senza `EVIOCGRAB`**: il Notebook riceve comunque gli eventi **[misurato]**.
  - 360 pacchetti/s regolari sia a contatto sia sospesa; con la penna sospesa arrivano già X/Y e distanza (0–~100) **[misurato]** → lo scheduler può preparare la finestra prima del contatto.
  - `BTN_TOOL_PEN` = penna in prossimità → segnale di presenza (passaggio a scansione lenta quando assente).
  - Coordinate penna: X 0–15624, Y 0–20832 = pixel schermo × **8,4** esatti, origine in alto a sinistra con `fb0/rotate` = 3 (verticale normale) **[misurato, T4/T7]**. Con lo schermo capovolto (`rotate` = 1) le coordinate grezze sono ruotate di 180°: pixel = (massimo − grezzo) / 8,4 su entrambi gli assi **[misurato, T6]**. Leggere comunque i massimi con `EVIOCGABS` all'avvio.
  - Pressione 0–4095; distanza 0–255; tilt ±9000 (centesimi di grado); penna base senza tasto/gomma (il kernel li dichiara, servono per la Premium Pen) **[misurato, T7]**.
  - `event4` "stylus-custom" (virtuale, range in pixel schermo 0–1860 × 0–2480) emette solo prossimità dentro/fuori, anche con lo schermo capovolto: da ignorare **[misurato, T4/T6]**.
- **Framebuffer**: driver `hwtcon_v2`, **1860×2480** visibili, **stride 1872**, 8 bpp grigio (**0 = nero, 255 = bianco**), area virtuale 1872×4960 di cui si usa solo la prima metà (`pan` sempre 0,0) **[misurato]**. Rileggere `pan` a ogni scansione completa per sicurezza **[ipotesi]**.
  - **Copiare sempre in RAM prima di elaborare**: copia a blocchi ~86–100 MB/s, ma lettura a parole direttamente sul framebuffer ~15 MB/s (memoria non in cache) **[misurato]**.
  - Costi misurati: frame completo 44 ms (`read()`) / 52 ms (copia da `mmap`); finestra 256×256 0,77 ms, 128×128 0,18 ms, 64×64 0,06 ms (copia da `mmap` riga per riga, più veloce di `pread` per riga).
- Griglia di tile (64×64 o 128×128, da tarare); hash veloce (xxhash) sulla copia in RAM; invio delle sole tile cambiate.
- Scheduler:
  - penna in prossimità/contatto → scansione a 30 Hz della zona attorno all'ultima posizione (+ margine);
  - sempre → scansione completa a 1–2 Hz (cambi pagina, menu, gomma ampia);
  - penna assente da N secondi → solo scansione lenta (risparmio batteria).
- **Rotazione** (D13): leggere rotazione e geometria dal driver (`FBIOGET_VSCREENINFO`; stride da `/sys/class/graphics/fb0/stride`) a ogni ciclo, con una cattura completa appena cambiano; il framebuffer contiene **sempre l'immagine dritta** come la vede l'utente, quindi il viewer non ruota ma si adatta alla dimensione **[misurato, T6/T6b]**. Mappatura penna grezza (X 0–15624, Y 0–20832) → pixel:
  - `rotate` 3, verticale: 1860×2480, stride 1872 → `(X, Y) / 8,4`;
  - `rotate` 1, verticale capovolto (quaderni): 1860×2480, stride 1872 → `(Xmax−X, Ymax−Y) / 8,4`;
  - `rotate` 2, orizzontale (PDF): 2480×1860, stride 2480 → `(Ymax−Y, X) / 8,4`;
  - `rotate` 0, orizzontale dall'altro lato: non misurato; per simmetria `(Y, Xmax−X) / 8,4` **[ipotesi]**.
- **Standby** (D12): non impedirlo. Il demone deve sopravvivere a standby/risveglio o essere riavviato dal client; al risveglio va inviato un keyframe.
- Trasporto: stdin/stdout del demone dentro la sessione SSH, su **WiFi** (D10).

### Client PC
- App nativa con finestra/canvas, finestra normale del desktop (D7, D15); ricostruisce il frame dalle tile; segue la rotazione comunicata dal demone (D13); ritaglio dei bordi UI.
- **Pausa manuale** (congela l'ultimo frame): opzionale, bassa priorità *(scelta del builder: era nel report iniziale; nessun automatismo, D11)*.
- Avvia il demone sul Kindle via SSH all'apertura e ci parla via stdin/stdout (D10); chiudendo il client il demone termina (D9).
- **Riconnessione automatica** quando il Kindle torna dallo standby o la rete cade (D12); mostra lo stato "disconnesso" senza chiudersi.
- **Batteria del Kindle** accanto allo stato, mentre è connesso (D21).
- **HUD diagnostico** con F12 (D22).

### Protocollo (bozza)
- Handshake: risoluzione, stride, bpp, dimensione tile, range assi penna.
- Messaggio tile: `{seq, x, y, w, h, codec, payload}` con payload lz4 (o zstd livello basso).
- Canale eventi penna (opzionale): `{t, x, y, pressure, state}` — utile per un cursore/indicatore penna nel viewer e per O4.
- Keyframe completo su richiesta del client (riconnessione).

## 5. Opzioni tracciate per fasi successive

- **O1 — XDamage**: ricevere i rettangoli modificati da X11 invece di scansionare. Contro: il percorso a bassa latenza dei tratti potrebbe scavalcare X **[ipotesi]**.
- **O2 — Hook sugli ioctl di refresh e-ink** (`LD_PRELOAD` o kprobe/ftrace): ogni aggiornamento visibile ne passa uno con il rettangolo **[ipotesi]**. Richiede T5 (`strace` compilato per ARM). Fragile agli aggiornamenti.
- **O3 — Overlay tratto da eventi penna**: non serve nel Notebook (T2). Nei PDF il framebuffer si aggiorna a fine segno (Fase 1), ma **wontfix** per decisione dell'utente (17/10/2026): al momento non interessa.
- **O4 — Kindle come tavoletta per il PC (`uinput`)**: stesso canale eventi penna (360 Hz, pressione, tilt disponibili). Riferimento: emberpad **[fonte]**.
- **O5 — App di disegno custom sul Kindle** con formato aperto: solo se il formato Notebook diventa un problema.
- **O6 — Mirroring PC → Kindle**: scartato (limiti dell'e-ink).
- **O7 — USB networking**: latenza/batteria potenzialmente migliori del WiFi; oggi non disponibile (vedi §2).

## 6. Rischi e incognite

| ID | Rischio / incognita | Stato |
|----|---------------------|-------|
| R1 | Tratti nel framebuffer solo a fine segno | **Escluso nel Notebook** (T2); presente nei PDF (Fase 1), accettato: O3 wontfix |
| R2 | Framebuffer non in cache → letture lente | **Confermato ma gestibile**: copia a blocchi in RAM, mai elaborare in place (T3) |
| R3 | Consumo batteria (scansione + WiFi) | CPU misurata in Fase 1: `kindle-daemon` 2–8% mentre si scrive, ~1 scansione al secondo a riposo; consumo di batteria ora **osservabile con l'HUD** (D22: corrente, autonomia, calo della sessione), misura vera ancora da fare |
| R4 | Un aggiornamento firmware potrebbe togliere l'accesso root o cambiare framebuffer e input | Aperto: testato solo sul firmware 5.19.3 |
| R5 | Formato notebook proprietario | Accettato (D2) |
| R6 | WiFi spento in standby → connessione persa durante la call | Accettato (D12): riconnessione automatica nel client; "keep reachable" attivo |
| R7 | IP del Kindle via DHCP che cambia | Prenotazione sul router, oppure IP configurabile nel client |
| R10 | In orizzontale framebuffer e/o coordinate penna potrebbero cambiare orientamento | **Chiarito** (T6/T6b): il framebuffer è sempre dritto, cambia la geometria in orizzontale e la mappatura della penna (vedi §4); resta da verificare `rotate` 0 |
| R11 | `/tmp` (= `/var/tmp`) è scrivibile da tutti senza sticky bit e sul Kindle girano processi non root: in teoria uno di loro potrebbe sostituire `/tmp/kindle-daemon` prima che root lo esegua | **Accettato** dall'utente (prototipo a uso personale); alternativa pronta: `/var/kindle-screenshare/` (RAM, solo root) |
| R8 | Il server SSH sul Kindle è software di terzi, non testato dal suo autore sullo Scribe | Funziona sul nostro dispositivo; da tenere d'occhio |
| R9 | Ritardo tratto → framebuffer misurato solo con granularità ~0,2 s | **Osservabile nell'HUD** (D22): il demone misura dal tocco della penna alla prima scansione che trova inchiostro (risoluzione ~33 ms, il periodo di scansione); un tocco senza inchiostro entro 1 s non conta |

## 7. Risultati dei test sul dispositivo

| Test | Esito | Dati |
|------|-------|------|
| **T1** — parametri framebuffer e input | Vedi §4 (fb `hwtcon_v2` 1860×2480, stride 1872, 8 bpp; penna `event2`, touch `event3`, `stylus-custom` `event4`) | — |
| **T2** — tratti nel framebuffer? | **Sì, in tempo reale**: 40 catture in 8 s, l'inchiostro arriva fino alla posizione della penna in ogni cattura; nulla di nuovo a penna sollevata | `tests/t2-*` |
| **T3** — velocità di lettura | `read()` 100 MB/s, copia da `mmap` 86 MB/s, lettura in place 15 MB/s, RAM 592 MB/s | `tests/t3-*` |
| **T4** — eventi penna | 360 Hz, hover con posizione e distanza, pressione 0–4095, tilt, scala ~8,3 | `tests/t4-*` |
| **T5** — chi aggiorna lo schermo | **Rinviato** (serve solo per O2) | — |
| **T6** — rotazione nei quaderni | **Fatto**: solo verticale dritto/capovolto, niente orizzontale. Capovolto → `rotate` 3→1, framebuffer ancora dritto, coordinate penna ruotate di 180° | `tests/t6-*` |
| **T7** — scala penna esatta | **Fatto**: X 0–15624, Y 0–20832 (8,4 px), pressione 0–4095, distanza 0–255, tilt ±9000; touch e `stylus-custom` in pixel schermo | `tests/t7-*` |
| **T6b** — orizzontale (PDF) | **Fatto**: `rotate` 2, framebuffer 2480×1860 stride 2480 dritto; penna con assi scambiati `(Ymax−Y, X)/8,4` (3 angoli su 4 registrati) | `tests/t6b-*`, `tests/t6-data/landscape-fbinfo.txt` |
| **Fase 1 end-to-end** (17/10) | **Funziona**: scrittura, gomma, evidenziatore e rotazioni in tempo reale nel Notebook; PDF in orizzontale con tratti al posto giusto; `kindle-daemon` al 2–8% di CPU mentre si scrive (14 MB), dropbear ~0% (D10 confermata); cambio pagina visibile in ~1,5–2 s; modalità aereo → "disconnesso" e riconnessione automatica; chiudendo il viewer il demone esce. Nei **PDF** il tratto arriva nel framebuffer a fine segno (R1 solo nei PDF) | uso via waypipe dal portatile |
| **T8** — cambio pagina (17/10) | Il Kindle ridisegna la pagina **~0,25–0,3 s dopo che il dito tocca** (prima di staccarlo), in un colpo solo. Con la sentinella del demone (campione di 1 riga su 16 ogni 20 ms per 2 s dopo un tocco, poi scansione completa) il cambio pagina compare nel viewer in **meno di 0,5 s** (prima 1,5–2 s) | `tests/t8-*` |

## 8. Roadmap

1. **Fase 0 (PC, senza Kindle):** "Kindle finto" che genera frame/tile di test → protocollo → viewer in finestra nativa.
2. **Fase 1:** ~~accesso SSH~~ ✔ · ~~test T1–T4~~ ✔ · ~~T6/T6b/T7~~ ✔ · ~~demone con scansione guidata dalla penna, avviato dal client via SSH, con rotazione e riconnessione~~ ✔ (17/10/2026).
3. **Fase 2:** tuning (dimensione tile, compressione, frequenze, batteria); ~~cambio pagina più rapido~~ ✔ (D18); ~~keepalive client → demone~~ ✔ (D19); ~~carica della batteria nel viewer~~ ✔ (D21); ~~HUD diagnostico~~ ✔ (D22); punti minori rimandati in Fase 0.
4. **Fase 3:** valutazione O1/O2 come ottimizzazione (con T5), eventuale O4/O7.

## 9. Decisioni aperte

- **Toolkit del viewer** (in Rust: es. winit + softbuffer/pixels, egui/eframe, iced, gtk4-rs).
- **Linguaggio del client PC**: proposta Rust, in un workspace Cargo con `kindle-daemon`, `pc-client` e un crate `protocol` condiviso; il client si compila nativamente sul PC.
- Dimensione tile e codec (lz4 vs zstd) — lasciati al builder, da tarare.
- Gestione dell'IP del Kindle (fisso da router vs configurazione nel client) — lasciata al builder.

## Struttura del progetto (oggi)

- `docs/report.md` — questo documento
- `build-kindle.sh`, `docker/Dockerfile` — build per il Kindle in Docker
- `tests/` — script, dati e risultati dei test T2–T7 e del benchmark `mmap` (`tests/t3-mmap/`)
- `crates/` — `protocol`, `sender`, `fake-kindle`, `pc-client`, `kindle-daemon`; `./cargo.sh` per compilare sul PC

## Come si usa

1. Sul Kindle: avviare il server SSH (dopo ogni riavvio).
2. Sul PC: `make` (compila viewer e demone), poi `sudo make install`; oppure `make installer` e, su ogni macchina Void, `sudo ./dist/kindle-screenshare-<versione>-x86_64.run` (`--uninstall` per rimuovere). Alla prima installazione COSMIC mostra l'icona solo dopo `pkill -u $USER -x cosmic-launcher` (si riavvia da solo; idem `cosmic-panel` per il dock) o al prossimo accesso: legge le cartelle delle icone all'avvio.
3. Avviare **Kindle Scribe** dal menu delle applicazioni. Al primo avvio si apre **Kindle → Impostazioni**: indirizzo (es. `192.168.1.161`), porta (2022), chiave privata facoltativa (vuota ⇒ agent ssh); se è indicata, sotto compare la sua chiave pubblica, da copiare in `usbnetlite/etc/dropbear/authorized_keys` sul Kindle.
4. In call: condividere la finestra **Kindle Scribe**; **F11** per lo schermo intero del solo canvas; **F12** per l'HUD diagnostico (visibile anche ai partecipanti mentre è acceso).
5. Sviluppo: `./target/release/pc-client -- ./target/release/fake-kindle` (Kindle finto; `--battery 12` per la batteria quasi scarica) o `--kindle root@<ip>`.

---

## Fonti

- FBInk + xdamage: https://www.mobileread.com/forums/showthread.php?p=3902531
- Refresh tramite ioctl specifici: https://git.blob42.xyz/Archives/koreader/raw/commit/01224e5f495a7b09e536dec3b43c5a94d9da2912/doc/Porting.md
- emberpad (Kindle Scribe come drawing pad per Linux): https://codeberg.org/wgrav/emberpad
