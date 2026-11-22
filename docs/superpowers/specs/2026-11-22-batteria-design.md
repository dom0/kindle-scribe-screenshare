# Batteria del Kindle nella barra di stato

*Design breve — 22 novembre 2026. Contesto: `docs/report.md` (D1–D20), `docs/superpowers/specs/2026-10-17-ui-installer-design.md`.*

## Perché

Durante una call il Kindle è lontano dalla vista e la sessione consuma batteria: vedere la carica nel viewer evita che si spenga a metà lavagna. L'utente la vuole **accanto a «Connesso»** nella barra dei menu, e accetta che la barra (e quindi la percentuale) sia visibile ai partecipanti quando condivide la finestra.

> **Aggiornamento (22/11, durante l'implementazione):** l'utente ha chiesto di non mostrare nulla sullo stato di ricarica e di usare sempre l'icona della batteria: il badge è un'icona disegnata + `80%`, rosso a ≤ 15 % (con o senza cavo). I font predefiniti di egui 0.37 non hanno emoji (⚡, 🔋 sarebbero quadratini), per questo l'icona è disegnata. Il protocollo porta ancora `charging`, ignorato dal viewer (utile all'HUD). Le righe sotto su ⚡ e «non in carica» sono superate.

## Obiettivi

- Badge di stato `Connesso · 80%`, con un segno di ricarica quando il Kindle è collegato all'alimentazione.
- Il valore arriva dal demone sul canale esistente (nessuna connessione in più).
- `fake-kindle` simula la batteria, così il viewer si sviluppa senza dispositivo.

## Non obiettivi

- Consumo istantaneo (`current_now`) e misura del calo per sessione (R3): vanno nell'HUD diagnostico (funzione 6).
- Avvisi o notifiche di batteria scarica, storico, grafici.
- Batteria visibile a schermo intero (F11): lì non c'è la barra, e resta così.

## Anti-obiettivi

- Nessun costo percepibile sul Kindle: niente processi avviati periodicamente, nessuna lettura del framebuffer in più.
- Un Kindle senza batteria leggibile non è un errore: il viewer funziona come oggi, senza percentuale.

## Approcci considerati

- **A — demone legge sysfs, nuovo messaggio nel protocollo** *(scelto dall'utente)*: costa una lettura di file ogni 30 s, viaggia nella sessione ssh esistente, funziona anche con `fake-kindle`.
- B — demone usa `lipc-get-prop com.lab126.powerd battLevel`: stesso numero (verificato: 80 = 80), ma avvia un processo ogni volta e dipende da uno strumento Amazon.
- C — il PC interroga il Kindle con un secondo `ssh … cat` ogni minuto: niente modifica al protocollo, ma una connessione ssh in più ogni volta (batteria, latenza, gestione errori) e niente supporto in `fake-kindle`. Scartato.

## Dati sul dispositivo (22/11, lettura in sola lettura)

`/sys/class/power_supply/` contiene due voci `type=Battery`:
- `bd71827_bat`: `capacity=80`, `status=Discharging`, `current_now=-146000`, `charge_full=2975000` — **quella buona**;
- `bq256xx-battery`: `type=Battery` ma **senza `capacity`**.

Quindi: la batteria è la prima voce (in ordine di nome) con `type=Battery` **e** `capacity` leggibile.

## Design

**Protocollo v4** (`crates/protocol`): `VERSION = 4`, nuovo messaggio `Battery { percent: u8, charging: bool }`, tipo `0x06`, corpo `percent` (0–100) + `charging` (0/1). Valori fuori range ⇒ `Malformed`, come per `Pen`. Il demone viene ricopiato a ogni connessione, quindi client e demone hanno sempre la stessa versione.

**Demone** (`crates/kindle-daemon`):
- All'avvio cerca la batteria in `/sys/class/power_supply` (percorso sovrascrivibile da opzione, per i test) con la regola sopra. Se non la trova: una riga su stderr, nessun messaggio `Battery`, il resto invariato.
- Legge `capacity` e `status` all'avvio e poi ogni **30 s** *(scelta di design)*. `charging` = `status` è `Charging` o `Full` *(scelta di design: «Full» significa collegato all'alimentazione)*.
- Invia `Battery` con il primo invio (dopo `Hello`) e poi solo quando `(percent, charging)` cambia. Meccanismo come `set_pen`: `Session` tiene il valore in sospeso e lo scrive al prossimo invio, prima di `FrameEnd`.
- Un errore di lettura successivo non ferma il demone: si salta quel giro.

**`fake-kindle`**: la sorgente può riportare una batteria (come `pointer()` oggi); opzione da riga di comando per percentuale e ricarica, con un valore predefinito fisso *(scelta di design)*.

**Viewer** (`crates/pc-client`):
- Lo stato condiviso tiene l'ultima `Battery` ricevuta; si azzera a ogni nuova sessione, così un valore vecchio non sopravvive a una riconnessione.
- Badge: solo quando lo stato è «Connesso» e c'è un valore, `Connesso · 80%`; in ricarica con un simbolo (⚡ se il font di egui lo disegna, altrimenti un'alternativa testuale breve — al builder). Con «Connessione…» / «Disconnesso» nessuna percentuale.
- Batteria **≤ 15 %** e non in carica: percentuale in rosso *(scelta di design)*.
- «Informazioni» mostra già `Protocollo v{VERSION}`: diventa v4 da sé.

**Test**: roundtrip e casi malformati del messaggio; scelta della batteria su un albero sysfs finto (due voci `Battery`, una senza `capacity`; nessuna batteria); invio dopo `Hello` e solo al cambiamento; azzeramento alla riconnessione; testo e colore del badge; `fake-kindle` → viewer end to end.

**Verifica sul dispositivo** (utente): percentuale uguale a quella del Kindle; collegando il cavo compare il simbolo di ricarica entro ~30 s.

## Lasciato al builder

Nomi di tipi e funzioni, dove vive il timer dei 30 s nel ciclo del demone, forma esatta dell'opzione di `fake-kindle`, glifo di ricarica.
