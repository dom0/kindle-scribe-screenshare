#!/bin/sh
# Kindle Scribe Screenshare — self-extracting installer (the archive follows
# the __ARCHIVE__ line). Built by `make installer`.
#   sudo ./kindle-screenshare-<version>-x86_64.run [--prefix DIR] [--uninstall]
set -eu

PREFIX=/usr/local
ACTION=install
while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) PREFIX=$2; shift 2 ;;
        --prefix=*) PREFIX=${1#--prefix=}; shift ;;
        --uninstall) ACTION=uninstall; shift ;;
        -h|--help) echo "uso: $0 [--prefix DIR] [--uninstall]"; exit 0 ;;
        *) echo "opzione sconosciuta: $1" >&2; exit 2 ;;
    esac
done

FILES="bin/kindle-screenshare
share/kindle-screenshare/kindle-daemon
share/applications/kindle-screenshare.desktop
share/icons/hicolor/scalable/apps/kindle-screenshare.svg"

refresh_caches() {
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q -t -f "$PREFIX/share/icons/hicolor" 2>/dev/null || true
    fi
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database -q "$PREFIX/share/applications" 2>/dev/null || true
    fi
}

if [ "$ACTION" = uninstall ]; then
    for f in $FILES; do rm -f "$PREFIX/$f"; done
    rmdir "$PREFIX/share/kindle-screenshare" 2>/dev/null || true
    refresh_caches
    echo "Kindle Scribe Screenshare rimosso da $PREFIX"
    exit 0
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
LINE=$(awk '/^__ARCHIVE__$/ { print NR + 1; exit }' "$0")
tail -n +"$LINE" "$0" | tar -xzf - -C "$TMP"
for f in $FILES; do
    case "$f" in
        bin/*|*/kindle-daemon) mode=755 ;;
        *) mode=644 ;;
    esac
    install -D -m "$mode" "$TMP/$f" "$PREFIX/$f"
done
refresh_caches
echo "Kindle Scribe Screenshare installato in $PREFIX"
echo "Avvialo dal menu (Kindle Scribe) oppure con: kindle-screenshare"
exit 0
__ARCHIVE__
