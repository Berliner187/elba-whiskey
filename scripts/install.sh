#!/bin/sh
# Install Elba as the command `elba`, so you can type `elba` from any folder.
set -eu
cd "$(dirname "$0")/.."

if ! command -v cargo >/dev/null 2>&1; then
  echo "Rust is not installed. Install it from https://rustup.rs, then run this again." >&2
  exit 1
fi

cargo install --path crates/elba-cli --locked --force
echo ""
echo "Installed. Type: elba"
case ":$PATH:" in
  *":$HOME/.cargo/bin:"*) ;;
  *) echo "Note: add ~/.cargo/bin to your PATH (open a new terminal, or run: source ~/.cargo/env)." ;;
esac
