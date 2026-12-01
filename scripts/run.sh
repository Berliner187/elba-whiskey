#!/bin/sh
# Build Elba if needed and start it.
# Usage: scripts/run.sh [elba options]   e.g. scripts/run.sh --selftest
set -eu
cd "$(dirname "$0")/.."

if ! command -v cargo >/dev/null 2>&1; then
  echo "Rust is not installed. Install it from https://rustup.rs, then run this again." >&2
  exit 1
fi

# Incremental: prints nothing and returns at once when nothing changed.
cargo build --release -q -p elba-cli
exec ./target/release/elba "$@"
