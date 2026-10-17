#!/bin/sh
# Checks `make install` / `make uninstall` with a prefix containing a space.
# Writes only under target/; run from the project root after `make`.
set -eu

ROOT="$PWD/target/space"
PREFIX="$ROOT test"
rm -rf "$ROOT" "$PREFIX"
mkdir -p "$ROOT"
touch "$ROOT/keep"

fail() { echo "FAIL: $*" >&2; exit 1; }

# Nothing installed yet: uninstall must not touch the sibling directory.
make -s uninstall PREFIX="$PREFIX"
[ -f "$ROOT/keep" ] || fail "uninstall removed $ROOT"

make -s install PREFIX="$PREFIX"
for f in bin/kindle-screenshare share/kindle-screenshare/kindle-daemon \
    share/applications/kindle-screenshare.desktop \
    share/icons/hicolor/scalable/apps/kindle-screenshare.svg; do
    [ -f "$PREFIX/$f" ] || fail "missing $PREFIX/$f"
done
[ -x "$PREFIX/bin/kindle-screenshare" ] || fail "viewer not executable"

make -s uninstall PREFIX="$PREFIX"
[ ! -e "$PREFIX/bin/kindle-screenshare" ] || fail "viewer still installed"
[ ! -e "$PREFIX/share/kindle-screenshare" ] || fail "daemon dir still installed"
[ -f "$ROOT/keep" ] || fail "uninstall removed $ROOT"

rm -rf "$ROOT" "$PREFIX"
echo "ok: install/uninstall with a space in PREFIX"
