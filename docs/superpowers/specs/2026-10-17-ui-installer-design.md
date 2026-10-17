# Viewer come app Linux: menu, impostazioni, schermo intero, installer

*Design — 17 ottobre 2026. Contesto: `docs/report.md` (D1–D19).*

## Perché

Oggi il viewer si lancia da terminale con opzioni lunghe (`--kindle root@… --identity …`), dalla cartella del progetto. L'utente lo vuole usare come una normale app desktop su **due macchine Void Linux** (workstation COSMIC e portatile): un'icona nel menu, impostazioni salvate, e un installer da copiare sulle macchine che non hanno Rust/Docker.

## Obiettivi

1. **Barra dei menu** nella finestra con impostazioni, informazioni, connetti/disconnetti, schermo intero.
2. **Impostazioni salvate** (connessione al Kindle), modificabili da una finestra modale.
3. **Schermo intero** del solo canvas, senza barra dei menu.
4. **Integrazione desktop**: icona, file `.desktop`, binario `kindle-screenshare` in `/usr/local`.
5. **Installer** in un unico file, costruito sul PC e copiabile su altre macchine Void.

## Non obiettivi

- Chiave ssh generata dall'app o autorizzazione automatica sul Kindle: si usano le chiavi ssh esistenti, e l'utente copia a mano la chiave pubblica sul Kindle.
- Pacchetti di distribuzione (xbps, deb, flatpak).
- Impostazioni diverse dalla connessione (per ora).
- Supporto a distribuzioni diverse da Void (non escluso, non verificato).

## Anti-obiettivi

- La finestra condivisa in call non deve mostrare dati sensibili: la modale delle impostazioni è una finestra modale separata dal canvas; in **schermo intero** si vede solo l'immagine del Kindle.
- Nessuna regressione su `--kindle …` e `-- comando` (usati per sviluppo e Kindle finto).

## Interfaccia (decisa con l'utente salvo dove indicato)

**Barra dei menu** (in alto, visibile solo fuori dallo schermo intero):
- **Kindle** → **Connetti** / **Disconnetti** (un'unica voce che cambia), **Impostazioni…**
- **Vista** → **Schermo intero** (F11)
- **Aiuto** → **Informazioni**
- A destra nella barra: **stato** con pallino colorato e testo — verde «Connesso», giallo «Connessione…», grigio «Disconnesso» *(scelta di design)*. **Niente indirizzo nella barra**: la barra fa parte della finestra condivisa; l'indirizzo si vede in Impostazioni e Informazioni *(scelta di design)*.

**Connetti / Disconnetti**:
- *Disconnetti* ferma la connessione (il comando ssh viene terminato, il demone sul Kindle esce come oggi) e **non** si ricollega da solo; resta visibile l'ultima immagine. Lo stato diventa «Disconnesso»; il messaggio grande sul canvas («Kindle disconnesso — nuovo tentativo…») compare solo per le cadute, non per una disconnessione voluta *(scelta di design)*.
- *Connetti* riparte con le impostazioni correnti.

**Finestra modale «Impostazioni»** (solo connessione, per ora). È una finestra di sistema separata (viewport egui), non un pannello sul canvas, così non compare nella finestra condivisa *(scelta di design)*; lo stesso vale per «Informazioni»:
- **Indirizzo** del Kindle (host o IP, es. `192.168.1.161`) — obbligatorio.
- **Porta** (predefinita `2022`) — numero 1–65535.
- **Chiave privata** (facoltativo, percorso di file): vuoto ⇒ ssh usa agent e chiavi standard.
- **Chiave pubblica**: casella in **sola lettura** con la chiave pubblica e un pulsante **Copia** (negli appunti), da incollare a mano in `usbnetlite/etc/dropbear/authorized_keys` sul Kindle *(richiesta dell'utente)*. È il `.pub` della chiave privata indicata (o, se manca, l'output di `ssh-keygen -y -f`), altrimenti il testo «nessuna chiave pubblica trovata». Con il campo «Chiave privata» vuoto il blocco è nascosto: ssh usa l'agent, e non si sa quale chiave il Kindle accetti *(deciso con l'utente alla prova, 17 ottobre)*.
- **Salva** / **Annulla**. Salva valida i campi (messaggio accanto al campo errato), scrive la configurazione e, se si era connessi o in connessione, si ricollega con i nuovi valori.
- L'utente ssh resta `root` (non esposto) *(scelta di design)*.

**Errori di connessione leggibili** *(scelta di design)*: lanciando dall'icona non c'è un terminale, quindi lo stderr del comando (ssh) va catturato invece che ereditato. I casi comuni diventano un motivo chiaro nella riga piccola dell'overlay di disconnessione (che già esiste), senza indirizzi né percorsi:
- `Connection refused` ⇒ «il Kindle rifiuta la connessione: avvia Dropbear SSH sul Kindle»
- `Permission denied` ⇒ «chiave non autorizzata sul Kindle: copia la chiave pubblica (Impostazioni)»
- `Host key verification failed` / `REMOTE HOST IDENTIFICATION HAS CHANGED` ⇒ «la chiave del Kindle è cambiata: controlla known_hosts»
- `No route to host` / `Connection timed out` / `Network is unreachable` ⇒ «Kindle non raggiungibile: è acceso, sul WiFi, con l'indirizzo giusto?»
- altri casi ⇒ il motivo attuale (codice di uscita).

L'ultima riga di stderr completa (che può contenere l'indirizzo) si vede solo nella modale Impostazioni, alla voce «Ultimo errore». Lo stderr catturato viene anche ripetuto su stderr del viewer, così da terminale non si perde nulla.

**Finestra «Informazioni»**: nome «Kindle Scribe Screenshare», versione (da Cargo), una riga di descrizione, versione del protocollo, percorso del file di configurazione *(scelta di design)*.

**Schermo intero**: F11 o *Vista → Schermo intero* entra; F11 o Esc esce. In schermo intero niente barra dei menu né decorazioni: solo il canvas (immagine, puntatore laser, eventuale messaggio di disconnessione).

**Avvio** *(scelta di design)*:
- Con configurazione valida ⇒ si connette subito.
- Senza configurazione (primo avvio) ⇒ si apre da sola la modale Impostazioni.
- `--kindle HOST` e `-- COMANDO…` hanno la precedenza sulla configurazione (sviluppo, Kindle finto) per **tutta la sessione** *(scelta di design)*:
  - Connetti/Disconnetti agiscono sulla destinazione da riga di comando;
  - la modale Impostazioni mostra e salva i valori del **file**, con la nota «avviato da riga di comando: le modifiche valgono dal prossimo avvio», e Salva non cambia la destinazione della sessione;
  - `--port`, `--identity`, `--known-hosts` valgono solo insieme a `--kindle`.
- Senza `--kindle` né `-- COMANDO`, la destinazione è la configurazione, e Salva ricollega con i nuovi valori.

## Configurazione e file dell'utente

- File: `$XDG_CONFIG_HOME/kindle-screenshare/config.toml` (default `~/.config/kindle-screenshare/config.toml`), con `host`, `port`, `identity` (facoltativo).
- `known_hosts` del Kindle: `$XDG_CONFIG_HOME/kindle-screenshare/known_hosts` (oggi è `kindle-setup/known_hosts` nel progetto; resta usabile con `--known-hosts`).
- La cartella si crea al primo salvataggio.
- **Vincolo per lo sviluppo**: chi sviluppa non deve scrivere fuori dalla cartella del progetto. Test e prove manuali impostano `XDG_CONFIG_HOME` dentro il progetto (es. `target/` o `.cache/`); il codice deve rispettare `XDG_CONFIG_HOME`.

## Demone da copiare sul Kindle

Il viewer cerca il binario ARM del demone in quest'ordine: `--daemon` ⇒ `<dir dell'eseguibile>/../share/kindle-screenshare/kindle-daemon` (installato) ⇒ `target/armv7-unknown-linux-musleabihf/release/kindle-daemon` relativo alla cartella corrente (sviluppo). Se non lo trova: messaggio chiaro (nello stato/nel canvas, non solo su stderr, perché da icona non c'è terminale).

## Installazione

- `Makefile` nel progetto:
  - `make` (o `make build`): compila il viewer (`./cargo.sh build --release -p pc-client`) e il demone (`./build-kindle.sh --release -p kindle-daemon`).
  - `make install` (con `sudo`), variabili `PREFIX` (default `/usr/local`) e `DESTDIR`.
  - `make uninstall`.
  - `make installer`: crea `dist/kindle-screenshare-<versione>-x86_64.run`.
- File installati:
  - `$PREFIX/bin/kindle-screenshare` (il viewer; il binario di sviluppo resta `pc-client`)
  - `$PREFIX/share/kindle-screenshare/kindle-daemon`
  - `$PREFIX/share/applications/kindle-screenshare.desktop` (nome uguale all'app id della finestra, `kindle-screenshare`, così COSMIC associa l'icona)
  - `$PREFIX/share/icons/hicolor/scalable/apps/kindle-screenshare.svg`
- **Installer `.run`**: script shell autoestraente con l'archivio dei file sopra. `sudo ./kindle-screenshare-<v>-x86_64.run` installa in `/usr/local`; `--prefix DIR` cambia destinazione; `--uninstall` rimuove. Dopo l'installazione aggiorna le cache di icone/desktop se i comandi esistono (`gtk-update-icon-cache`, `update-desktop-database`), senza fallire se mancano.
- Target: Void Linux x86_64 con glibc (tutte le macchine dell'utente).

## Icona

SVG disegnato apposta *(scelta di design, da mostrare all'utente prima del merge)*: tablet stilizzato con un tratto di penna e un puntino rosso (il puntatore laser), leggibile anche a 32 px.

## Lasciato al builder

Organizzazione dei moduli dell'interfaccia, crate per TOML/serde, gestione degli appunti (egui), dettagli dello script `.run`, nomi dei target interni del Makefile, testo esatto della descrizione in «Informazioni».
