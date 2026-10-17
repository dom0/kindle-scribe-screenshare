#!/usr/bin/env bash
# Host cargo with CARGO_HOME inside the project: nothing is written to ~/.cargo.
set -euo pipefail
CARGO_HOME="$(cd "$(dirname "$0")" && pwd)/.cache/cargo" exec cargo "$@"
