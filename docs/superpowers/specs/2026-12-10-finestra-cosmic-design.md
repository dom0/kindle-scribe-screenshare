# La finestra in stile COSMIC

*Design — 10 dicembre 2026. È il porting della finestra fatta in `../kindle-scribe-annotator`: spec
`docs/superpowers/specs/2026-12-10-finestra-cosmic-design.md` di quel progetto (variante B dello studio su Claude
Design, e la sezione «Il tema che cambia, e gli altri desktop»). La bozza di questa finestra è su Claude Design, tela
«Screenshare in stile COSMIC»: Connesso, Riconnessione, Disconnesso a mano col menu aperto (tema chiaro), HUD acceso;
l'utente l'ha approvata («mi piace moltissimo»). Le scelte fatte da Claude, non dall'utente, sono segnate **[scelta di
Claude]**.*

## Perché

Nell'annotatore l'utente ha trovato la barra di solo testo «molto anni 80» e ha voluto una finestra che segua le
linee guida di COSMIC e il tema del desktop, anche quando cambia, anche fuori da COSMIC. Il risultato gli piace
(«funziona tutto») e vuole lo stesso aspetto qui. La finestra di screenshare si condivide in videochiamata: la barra
la vedono anche gli altri.

## Obiettivi

- La finestra prende dal desktop chiaro o scuro, colori, angoli, font e icone, e li segue quando cambiano, come
  l'annotatore: su COSMIC dai suoi file, altrove dal portale XDG (vedi la spec dell'annotatore).
- La barra di menu «Kindle · Vista · Aiuto» diventa una barra di comandi come la variante B (schizzo sotto).
- Lo sfondo attorno all'immagine del Kindle, il riquadro di stato sopra l'immagine e le finestre Impostazioni e
  Informazioni prendono i colori del tema.

```
┌──────────────────────────────────────────────────────────────┐
│ [▶ Connetti]  │  [⛶] [HUD]           ● Connesso  ▭ 80%   [☰] │
├──────────────────────────────────────────────────────────────┤
│  ┌────────────────────────────────────────┐                  │
│  │ ⚠ Kindle disconnesso — nuovo tentativo │                  │
│  │   tra 3 s                              │                  │
│  │   ssh: connect to host … timed out     │                  │
│  └────────────────────────────────────────┘                  │
│                  immagine del Kindle                         │
└──────────────────────────────────────────────────────────────┘
```

## Non obiettivi

- Toccare l'immagine del Kindle, il puntatore rosso, il demone, il protocollo, la connessione.
- Cambiare l'HUD diagnostico: resta monospazio, nero semitrasparente, con le etichette colorate (i colori hanno un
  significato). **[scelta di Claude]**
- Cambiare la disposizione delle Impostazioni e delle Informazioni: solo colori, font e angoli.
- I comandi nella barra del titolo (variante A), libcosmic, Flatpak, contrasto alto: come nell'annotatore.
- Un pacchetto comune ai due progetti (vedi «Approcci»).

## Cose che renderebbero il lavoro un fallimento anche se «funziona»

- L'immagine del Kindle diventa più lenta o scatta: seguire il tema non deve costare fotogrammi.
- Nella barra, che è parte della finestra condivisa, compare l'indirizzo del Kindle o un percorso (oggi è vietato
  apposta: `menu.rs`, «No address here»).
- Smette di funzionare qualcosa che c'è oggi: F11, Esc, F12, la riconnessione da sola, Disconnetti che lascia
  l'ultima immagine, la barra disattivata mentre le Impostazioni sono aperte, lo schermo intero senza barra.
- Fuori da COSMIC la finestra è illeggibile o non parte.

## Vincoli e fatti noti

- `crates/pc-client` usa eframe **0.37** (glow); il codice dell'annotatore è scritto per **0.38**. Prima si porta
  eframe a 0.38, da solo, con i test verdi.
- Dipendenze nuove, le stesse dell'annotatore: `egui_extras` 0.38 (solo `svg`), `ron` 0.12, `notify` 9,
  `zbus` 5 con `default-features = false, features = ["async-io", "blocking-api"]`.
- La finestra parte larga 600 px: la barra deve starci.
- Icone, cercate per nome come nell'annotatore (tema dell'utente, poi Cosmic, poi Adwaita), tutte presenti in Cosmic:
  `media-playback-start` (Connetti), `media-playback-stop` (Disconnetti), `view-fullscreen` (Schermo intero),
  `utilities-system-monitor` (HUD; manca in Adwaita, lì il pulsante mostra la scritta «HUD»), `open-menu` (menu),
  `dialog-warning` (riquadro di stato).
- Test: `./cargo.sh test -p pc-client`, `./cargo.sh clippy --all-targets`, `./cargo.sh fmt`.

## Approcci considerati

1. **Copiare i quattro moduli dell'annotatore** (`theme.rs`, `desktop.rs`, `icons.rs`, `widgets.rs`, con i loro
   test) in `pc-client` e adattarli. *Scelto*: i due progetti restano indipendenti, ognuno si compila e si installa
   da solo.
2. Un crate comune, preso con un percorso relativo o da git: lega due repository separati, e un clone di uno solo
   non si compila più.
3. Riscrivere qui lo stile da capo: rifà un lavoro già provato dall'utente.

## Come funziona

### Il tema

Come nell'annotatore: `desktop::start` all'avvio sceglie COSMIC o il portale, dà il primo aspetto (tema e icone) e
un canale da cui arrivano i successivi; l'app li prende all'inizio di ogni fotogramma e sveglia anche le Impostazioni
e le Informazioni se sono aperte. Il tema imposta lo stile del contesto egui, quindi vale per tutte le finestre.

### La barra

Alta 48 px, sfondo del tema, come nell'annotatore. Da sinistra:

- **Connetti** (icona e scritta) quando non c'è connessione, nel colore d'accento; **Disconnetti** (icona e
  scritta) mentre è connesso o sta connettendo, normale. **[scelta di Claude]**: il colore d'accento va al passo
  successivo, e da connesso non ce n'è uno.
- un separatore, poi **Schermo intero** e **HUD** con la sola icona e il suggerimento «Schermo intero (F11)», «HUD
  diagnostico (F12)». Il pulsante HUD resta premuto mentre l'HUD è acceso. **[scelta di Claude]**
- a destra, da destra a sinistra: il **menu ☰** con «Impostazioni…» e «Informazioni»; la **batteria** (il disegno di
  oggi e la percentuale, solo da connesso); lo **stato** con il pallino, come lo stato del Kindle dell'annotatore (le
  parole spariscono se non c'è posto, restano nel suggerimento).
- Colori dello stato **[scelta di Claude]**: Connesso col verde del tema (`success`), Connessione… e Disconnesso col
  colore del testo. Batteria col colore del testo, rossa del tema (`destructive`) al 15% e sotto.
- Mentre le Impostazioni sono aperte la barra è disattivata, come oggi. A schermo intero non c'è.

### Il riquadro di stato

Stesso posto e stesso testo di oggi (in alto a sinistra sull'immagine, sotto l'HUD se è acceso), ma con lo sfondo
`raised` del tema, il colore del testo, gli angoli del tema e l'icona `dialog-warning` quando è disconnesso. Non si
chiude: dice lo stato. **[scelta di Claude]**

L'avviso senza impostazioni non può più dire «Kindle → Impostazioni»: diventa «nessun Kindle configurato: apri le
Impostazioni dal menu in alto a destra» (e «impostazioni non valide: correggile nelle Impostazioni, dal menu in alto a
destra»). **[scelta di Claude]**

### Attorno all'immagine

Lo sfondo `#303030` diventa il colore `container` del tema. L'immagine, il puntatore e l'HUD restano come sono.

### Impostazioni e Informazioni

Prendono lo stile del contesto: colori, font, angoli. Disposizione, testi e pulsanti restano quelli di oggi, come
nell'annotatore.

## La prova

Dopo l'installazione, sul desktop dell'utente; il Kindle serve per i passi 2 e 4.

1. La finestra si apre col tema di COSMIC; la barra ha Connetti/Disconnetti, schermo intero, HUD, stato, batteria,
   menu; a 600 px ci sta tutta.
2. Connessione col Kindle: lo stato passa da Connessione… a Connesso, compare la batteria; Disconnetti lascia
   l'ultima immagine e Connetti torna in colore d'accento.
3. F11, Esc, F12 e i due pulsanti fanno quello che facevano i menu; a schermo intero niente barra.
4. Kindle spento o fuori portata: il riquadro di stato col tema, il conto alla rovescia, la riconnessione da sola.
5. Impostazioni e Informazioni dal menu ☰, con i colori del tema.
6. COSMIC da scuro a chiaro e un altro accento con la finestra e le Impostazioni aperte: seguono subito.
7. `XDG_CURRENT_DESKTOP=GNOME kindle-screenshare`: tema dal portale, accento di COSMIC.

## Lasciato a chi costruisce

- Cosa dei quattro moduli copiati serve davvero qui (per esempio l'annotatore ha colori per la pagina e la barretta
  che qui non servono): si tolgono le parti inutili, si tengono i loro test.
- Dove vanno le funzioni di disegno della barra (`menu.rs` oggi): nome e confini dei file.
- Il colore esatto del testo secondario del riquadro di stato.
