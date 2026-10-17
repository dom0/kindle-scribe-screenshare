# Kindle Scribe Screenshare — build, install, and a self-extracting installer.
#   make                     build the viewer and the Kindle daemon
#   sudo make install        install into $(PREFIX) (no build under sudo)
#   sudo make uninstall
#   make installer           dist/kindle-screenshare-<version>-x86_64.run

PREFIX ?= /usr/local
DESTDIR ?=
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)

VIEWER := target/release/pc-client
DAEMON := target/armv7-unknown-linux-musleabihf/release/kindle-daemon
STAGE := target/installer-stage
RUN := dist/kindle-screenshare-$(VERSION)-x86_64.run

.PHONY: all build install uninstall installer

all: build

build:
	./cargo.sh build --release -p pc-client
	./build-kindle.sh --release -p kindle-daemon

# $(call install_tree,ROOT): lay out the installed files under ROOT.
define install_tree
	@test -x $(VIEWER) && test -f $(DAEMON) || { echo "manca il build: esegui prima 'make'" >&2; exit 1; }
	install -D -m 755 $(VIEWER) "$(1)/bin/kindle-screenshare"
	install -D -m 755 $(DAEMON) "$(1)/share/kindle-screenshare/kindle-daemon"
	install -D -m 644 packaging/kindle-screenshare.desktop "$(1)/share/applications/kindle-screenshare.desktop"
	install -D -m 644 packaging/kindle-screenshare.svg "$(1)/share/icons/hicolor/scalable/apps/kindle-screenshare.svg"
endef

install:
	$(call install_tree,$(DESTDIR)$(PREFIX))
	-@command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t -f "$(DESTDIR)$(PREFIX)/share/icons/hicolor" 2>/dev/null
	-@command -v update-desktop-database >/dev/null && update-desktop-database -q "$(DESTDIR)$(PREFIX)/share/applications" 2>/dev/null

uninstall:
	rm -f "$(DESTDIR)$(PREFIX)/bin/kindle-screenshare"
	rm -f "$(DESTDIR)$(PREFIX)/share/applications/kindle-screenshare.desktop"
	rm -f "$(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/kindle-screenshare.svg"
	rm -rf "$(DESTDIR)$(PREFIX)/share/kindle-screenshare"

installer:
	rm -rf $(STAGE)
	$(call install_tree,$(STAGE))
	mkdir -p dist
	tar -C $(STAGE) -czf target/installer-payload.tar.gz .
	cat packaging/installer.sh target/installer-payload.tar.gz > $(RUN)
	chmod 755 $(RUN)
	@echo "creato $(RUN)"
