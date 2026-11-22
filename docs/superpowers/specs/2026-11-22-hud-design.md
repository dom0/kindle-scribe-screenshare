# HUD diagnostico (F12), stile MangoHud

*Design — 22 novembre 2026. Contesto: `docs/report.md` (D1–D21), `docs/superpowers/specs/2026-11-22-batteria-design.md`.*

## Perché

Capire come si comporta il mirroring mentre lo si usa: carico e temperatura del Kindle, consumo di batteria (R3, mai misurato), qualità del WiFi, traffico, ritardi (R9). Serve anche alla Fase 2 (tuning di tile, compressione, frequenze). L'utente vuole **un overlay simile a MangoHud** e trova utili **tutte** le informazioni proposte; ha approvato l'aspetto qui sotto («va bene così») e ha chiesto di procedere in autonomia.

## Obiettivi

Riquadro nero semitrasparente in alto a sinistra sopra l'immagine, testo monospazio piccolo, etichette colorate, **F12** per accenderlo e spegnerlo (anche a schermo intero). Contenuto (valori aggiornati ogni secondo):

```
KINDLE  CPU 12%  demone 4,2%  24,4°C  RAM 482 MB
BATT    80%  −161 mA  4,11 V  ~16 h  sessione −3% in 40 min
WIFI    −66 dBm
LINK    RTT 38 ms  12 agg/s  85 kB/s
TILE    6/agg  lz4 ×7,4  copia 3/45 ms
PENNA   inchiostro 45 ms
        ▁▂▅▇▃▂▁▁▂▆▇▅▂▁   kB/s, ultimi 60 s
```

- **CPU** totale del Kindle (tutti i core) e del **demone** (per core, come `top`); **temperatura CPU**; **RAM** disponibile.
- **Batteria**: percentuale, corrente istantanea con segno (negativa = scarica), tensione, **autonomia stimata** (carica residua / corrente media, solo in scarica), **bilancio della sessione** (calo di percentuale dal primo valore ricevuto in questa esecuzione dell'app, mostrato dopo 1 minuto).
- **WiFi**: livello del segnale in dBm.
- **Link** (misurato sul PC): RTT, aggiornamenti al secondo (`FrameEnd` con almeno una tile), kB/s ricevuti.
- **Tile**: tile per aggiornamento, rapporto di compressione (byte grezzi / byte ricevuti), tempo di copia del framebuffer nel demone (ultima copia di una finestra / dell'intera pagina).
- **Penna → inchiostro**: ritardo, misurato sul Kindle, tra il movimento della penna a contatto e la prima scansione che trova inchiostro nuovo (media dell'ultimo secondo; risoluzione ~33 ms, il periodo di scansione).
- **Grafico**: kB/s, un valore al secondo, ultimi 60 s.
- Un valore non disponibile si mostra come `—`. Da disconnesso il riquadro resta, in grigio, con gli ultimi valori.

## Non obiettivi

- Registrazione su file, esportazione, grafici di altre grandezze, configurazione delle righe.
- Temperatura della batteria: l'unità di `temp` del gauge non è chiara (22 da sysfs, 2200 dalla thermal zone); si mostra solo quella della CPU *(scelta di design)*.

## Anti-obiettivi

- **Nessun costo con l'HUD spento**: il demone raccoglie e manda statistiche solo dopo che il client le ha chieste.
- **Mai acceso per sbaglio in call**: spento a ogni avvio dell'app, nessuna persistenza dello stato.
- Nessun processo avviato sul Kindle per raccogliere i dati (solo letture di `/proc` e `/sys`).

## Approcci considerati

- **A — statistiche dal demone nel protocollo, su richiesta (scelto)**: v5 con `WantStats(bool)` (client → demone) e `Stats` (demone → client, 1/s mentre richiesto). Le misure del link le fa il client da sé.
- B — statistiche sempre inviate: più semplice (nessun comando), ma letture continue sul Kindle anche con l'HUD spento: scartato per l'anti-obiettivo.
- C — HUD in una finestra separata (non condivisa in call): l'utente ha chiesto un overlay.

## Design

**Protocollo v5** (`crates/protocol`):
- `Ping { seq: u32 }` (prima senza corpo): il client numera i ping.
- `WantStats(bool)`, client → demone, tipo `0x12`.
- `Stats(Stats)`, demone → client, tipo `0x07`. Ogni campo è facoltativo (byte di presenza 0/1 + valore; altro ⇒ `Malformed`): CPU totale e demone (‰), temperatura CPU (decimi di °C), RAM disponibile (kB), WiFi (dBm), corrente istantanea e media (mA, con segno), tensione (mV), carica residua (mAh), ultima copia finestra / pagina (µs), ritardo inchiostro (ms), eco del ping `{ seq, hold_us }`.
- **RTT senza risposta immediata**: il demone ricorda l'ultimo `Ping` ricevuto e il momento; nella `Stats` successiva lo restituisce con il tempo trattenuto (`hold_us`). Il client calcola `RTT = arrivo − invio(seq) − hold`. Così non serve che il thread che legge i comandi scriva su stdout.

**Demone**:
- Il lettore dei comandi (`sender::spawn_command_reader`) registra `WantStats` e l'ultimo `Ping { seq }` con il suo istante.
- Un raccoglitore di statistiche legge, a ogni campione: `/proc/stat` (CPU totale, delta tra campioni), `/proc/self/stat` (utime+stime del demone, delta, rapportato ai tick di un core), `/sys/class/thermal/thermal_zone*/` (prima zona il cui `type` contiene `cpu`: sul Kindle `mtktscpu`, in m°C), `/proc/meminfo` (`MemAvailable`), `/proc/net/wireless` (riga `wlan0`, campo level; il Kindle lo stampa come byte senza segno, 190 = −66 dBm), e dalla batteria già trovata `current_now`, `current_avg` (µA), `voltage_now` (µV), `charge_now` (µAh). Radici `/proc` e `/sys` sovrascrivibili per i test. Un file mancante lascia il campo vuoto.
- Il ciclo misura la durata di ogni copia del framebuffer (finestra e pagina) e il ritardo inchiostro: istante del primo movimento della penna a contatto non ancora «visto»; quando una scansione di finestra trova tile cambiate, campione = ora − quell'istante.
- Mentre `WantStats` è vero, ogni **1 s** compone una `Stats` e la passa a `Session` (scritta al prossimo invio, prima di `FrameEnd`). `fake-kindle` risponde con valori sintetici plausibili, così l'HUD si sviluppa senza dispositivo.

**Viewer**:
- Il thread di connessione conta i byte letti (wrapper sul lettore), le tile e i byte grezzi, gli aggiornamenti; ogni secondo chiude una finestra di misura (tassi + un punto nel grafico, 60 punti). Numera i `Ping`, ricorda gli invii recenti, calcola l'RTT dall'eco. Dopo l'`Hello` e quando l'utente accende o spegne l'HUD manda `WantStats`. Alla riconnessione azzera tassi e RTT; le ultime statistiche del Kindle restano (in grigio da disconnesso).
- Il primo valore della batteria in questa esecuzione dell'app fa da riferimento per il bilancio della sessione.
- Il testo delle righe è prodotto da una funzione pura (testabile); il disegno usa il painter di egui (riquadro, testo monospazio, barre del grafico). I glifi usati devono essere nei font predefiniti di egui (test, come per la batteria); se `−`, `°`, `×` o `▁` mancano, si usano alternative ASCII o si disegna.

**Test**: roundtrip e casi malformati dei nuovi messaggi; lettore comandi (`WantStats`, `Ping` con seq); raccoglitore su alberi `/proc` e `/sys` finti (valori del Kindle reale, file mancanti, WiFi 190 ⇒ −66); demone: niente `Stats` senza richiesta, `Stats` con richiesta, eco del ping, ritardo inchiostro con un tratto simulato; client: `WantStats` inviato dopo `Hello` e al cambio, tassi del link, RTT, formattazione delle righe (valori, `—`, autonomia, sessione), glifi.

**Verifica sul dispositivo** (utente): F12 mostra valori sensati (CPU demone 2–8 % mentre si scrive, come in Fase 1; corrente ~150 mA; RTT di qualche decina di ms); con l'HUD spento il demone non manda statistiche.

## Lasciato al builder

Nomi, struttura dei moduli, colori delle etichette, dimensioni del riquadro e del testo, scelta tra glifo e disegno per il grafico.
