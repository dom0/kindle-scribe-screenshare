# Kindle Scribe Screenshare

> **Disclaimer: personal proof of concept, developed entirely with AI.** The
> code, tests and documentation were written by an AI coding assistant
> (Claude Code), directed and tested by hand by the author. It is not a
> maintained product. It was built and tested on a single device (Kindle
> Scribe, 1st generation, firmware 5.19.3) with Void Linux and the COSMIC
> desktop (Wayland). Expect rough edges. The user interface is in Italian.

Mirror the screen of a Kindle Scribe to a window on a Linux PC, in real time.
You write in the Kindle's own Notebook app, as usual, and the PC shows the
page as you write. In a video call (Meet, Zoom, …) you share that window like
any other, which turns the Kindle into a whiteboard.

## How it works

- **On the Kindle**, a small daemon (Rust, static ARMv7 binary) copies the
  framebuffer and reads the pen from `/dev/input/stylus`, read-only, without
  grabbing it, so the Notebook app keeps working normally. It rescans the area
  around the pen about 30 times a second, the whole screen about once a
  second, and the screen right after a touch to catch page turns. Only tiles
  that changed are sent, compressed with lz4.
- **On the PC**, the app connects with `ssh`, copies the daemon to the
  Kindle's `/tmp` (RAM) and starts it. The image travels over that same ssh
  session, so no port is opened on the Kindle and nothing is installed
  permanently. Closing the app stops the daemon. The daemon also exits on its
  own if the PC goes silent for 10 seconds.
- **The viewer** is a native window (egui/eframe) in the style of COSMIC.
  It takes the desktop's theme and follows it while open: on COSMIC from
  its theme files, on other desktops from the desktop portal (light or
  dark, accent colour). It follows rotation
  (portrait, upside down, landscape), shows a red pointer where the pen
  hovers, reconnects by itself when the Kindle wakes from standby, and has a
  canvas-only fullscreen mode. Next to the connection status it shows the
  Kindle's battery charge (red at 15% or less), which the daemon reads from
  sysfs every 30 seconds.
- **F12** shows a diagnostic HUD in the style of MangoHud: the Kindle's CPU
  load (total and the daemon's), CPU temperature and free memory; battery
  current, voltage, time left and the drain since the app started; WiFi
  signal; round-trip time, updates and kB per second (with a one-minute
  graph); tiles per update, compression, framebuffer copy time; and the
  delay from pen to ink on the Kindle. The daemon collects these only while
  the HUD is on.

## What you need on the Kindle

- A **Kindle Scribe, 1st generation (2022)**. Other models are untested.
- **A root shell on the device.** The stock firmware does not allow this, so
  the Kindle must already be jailbroken. This project does not cover that and
  provides no tools for it. Modifying your device is your own responsibility
  and may void its warranty.
- An **SSH server on the Kindle**, reachable over WiFi and accepting key-based
  login as `root`. Development used Dropbear on port 2022. The app's Settings
  window shows the public key of the configured private key, ready to add to
  the server's `authorized_keys`.
- The Kindle and the PC on the **same trusted network**.

Nothing else is installed on the Kindle: the daemon is copied to `/tmp` at
every connection and is gone after a reboot.

## What you need on the PC

- **To run the app:**
  - Linux x86_64 with Wayland or X11 and OpenGL;
  - the OpenSSH client (`ssh`);
  - `ssh-keygen` (optional), to show the public key when there is no `.pub`
    file next to the private key.
- **To build it:**
  - Rust (edition 2024, tested with 1.99);
  - Docker, which cross-compiles the Kindle daemon, so no ARM toolchain is
    needed on the host;
  - `make`.

## Build and install

```sh
make                   # build the viewer and the Kindle daemon
sudo make install      # install into /usr/local (PREFIX=… and DESTDIR=… supported)
sudo make uninstall
```

`make` never needs root, and `make install` never builds. Cargo's downloads
stay in the project (`.cache/cargo`). The Docker image
(`kindle-scribe-screenshare-build`) is created on first use; remove it with
`docker rmi kindle-scribe-screenshare-build`.

To install on other machines without building there:

```sh
make installer         # creates dist/kindle-screenshare-<version>-x86_64.run
sudo ./kindle-screenshare-<version>-x86_64.run [--prefix DIR]
sudo ./kindle-screenshare-<version>-x86_64.run --uninstall
```

The viewer is linked against the build machine's glibc, so install it on a
similar distribution.

Installed files:
- `bin/kindle-screenshare`, the viewer;
- `share/kindle-screenshare/kindle-daemon`, copied to the Kindle at every
  connection;
- a `.desktop` entry and an icon.

## Usage

1. Start the SSH server on the Kindle. Depending on how you set it up, you
   may need to do this after every reboot.
2. Open **Kindle Scribe** from the application menu, or run
   `kindle-screenshare`. On the first start the settings window
   (**☰ → Impostazioni…**, top right) opens. Enter:
   - the Kindle's address;
   - the port (default 2022);
   - optionally a private key (empty: the ssh agent and the default keys).

   Settings are saved in `~/.config/kindle-screenshare/config.toml`, and the
   Kindle's host key in `known_hosts` in the same directory (accepted on the
   first connection).
3. Write on the Kindle. To share it in a call, share the **Kindle Scribe**
   window. **F11** shows only the page, fullscreen; **Esc** leaves fullscreen.
   **F12** toggles the diagnostic HUD. It is off at every start; while it is
   on, the other people in the call see it too.

The bar at the top, from the left:
- **Connetti / Disconnetti** (connect / disconnect); Connetti is in the
  accent colour;
- **Schermo intero** (fullscreen, also F11) and **HUD diagnostico**
  (diagnostic HUD, also F12; the button stays pressed while it is on);
- on the right, the connection status and, while connected, the Kindle's
  battery charge;
- **☰:** Impostazioni… (settings) and Informazioni (about).

The bar is part of the window you share, so the other people in the call see
it too; fullscreen hides it.

On COSMIC, after the first install the icon may only appear after a new login
or after `pkill -u $USER -x cosmic-launcher` (and `cosmic-panel` for the
dock), which restart by themselves.

Command-line options (`kindle-screenshare --help`):

```sh
kindle-screenshare --kindle root@<address> [--port 2022] [--identity <key>]  # one-off session, ignores the saved settings
kindle-screenshare --crop X,Y,W,H     # show only part of the screen, in Kindle pixels
```

## Development

```sh
./cargo.sh test                                       # unit and integration tests
./cargo.sh build --release -p pc-client -p fake-kindle
./target/release/pc-client -- ./target/release/fake-kindle --scenario writing   # or pages, rotate
./target/release/pc-client -- ./target/release/fake-kindle --battery 12         # low battery (default 80)
```

`fake-kindle` simulates the daemon, so the viewer and the protocol can be
developed without a device.

Layout of the code:
- `crates/protocol`: wire format (geometry, tiles, pen, keepalive, battery, statistics);
- `crates/sender`: framebuffer copy and tile diffing;
- `crates/kindle-daemon`: the Kindle side;
- `crates/pc-client`: the viewer;
- `crates/fake-kindle`: the simulated Kindle;
- `docs/`: design report and implementation plans (in Italian).

## Limitations

- **Mirroring only, one way (Kindle → PC).** The pen does not control the PC.
- **PDFs:** in annotated PDFs the Kindle draws a stroke only when the pen
  lifts, so the stroke reaches the PC at the same moment.
- **Page turns** take up to about half a second to show up on the PC.
- **Battery impact** has not been measured.
- **Landscape rotated the other way** has not been verified.
- **Security of `/tmp`:** on the Kindle, `/tmp` is writable by every user and
  has no sticky bit. In theory, a non-root process on the Kindle could replace
  the daemon between the copy and its execution as root. This is acceptable
  for a personal prototype. Use only on networks you trust.

## Trademarks

This is an independent project, not affiliated with or endorsed by Amazon.
Kindle and Kindle Scribe are trademarks of Amazon.com, Inc. or its
affiliates.

## License

Copyright (C) 2026 Domenico Martella

This program is free software: you can redistribute it and/or modify it
under the terms of the GNU General Public License as published by the Free
Software Foundation, either version 3 of the License, or (at your option) any
later version.

This program is distributed in the hope that it will be useful, but WITHOUT
ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS
FOR A PARTICULAR PURPOSE. See the [GNU General Public License](LICENSE) for
more details. Use it at your own risk.
