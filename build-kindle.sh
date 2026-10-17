#!/usr/bin/env bash
# Cross-compile for the Kindle Scribe (armv7, static musl) inside Docker.
# Usage: ./build-kindle.sh [cargo build args], e.g.
#   ./build-kindle.sh --release --manifest-path tests/t3-mmap/Cargo.toml
# Nothing is written outside the project: cargo downloads go to .cache/cargo
# (delete it to drop the cache), build output to the usual target/ dirs.
# `docker rmi kindle-scribe-screenshare-build` removes the image.
set -euo pipefail
cd "$(dirname "$0")"

IMAGE=kindle-scribe-screenshare-build
TARGET=armv7-unknown-linux-musleabihf

if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
    docker build -t "$IMAGE" docker/
fi

mkdir -p .cache/cargo
exec docker run --rm --user "$(id -u):$(id -g)" \
    -v "$PWD:/work" -w /work \
    -e CARGO_HOME=/work/.cache/cargo -e HOME=/tmp \
    "$IMAGE" cargo build --target "$TARGET" "$@"
