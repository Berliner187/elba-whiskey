#!/bin/sh
# One version for the whole product: [workspace.package] in the root Cargo.toml.
#   sh scripts/check-version.sh            every crate must inherit it
#   sh scripts/check-version.sh v3.2.0     ... and the tag must be that version (or a pre-release of it)
#   sh scripts/check-version.sh --print    print the version
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n '/^\[workspace.package\]/,/^\[/{s/^version = "\(.*\)"/\1/p;}' Cargo.toml | head -1)
[ -n "$V" ] || { echo "no version in [workspace.package] of Cargo.toml" >&2; exit 1; }
if [ "${1:-}" = "--print" ]; then echo "$V"; exit 0; fi
bad=0
for f in crates/*/Cargo.toml; do
  if ! grep -q '^version.workspace = true' "$f"; then
    echo "$f has its own version: use  version.workspace = true" >&2
    bad=1
  fi
done
if [ -n "${1:-}" ]; then
  T=${1#v}
  case "$T" in
    "$V"|"$V"-*) ;;
    *) echo "tag $1 does not match the version $V in Cargo.toml. Change Cargo.toml first, then tag." >&2; bad=1 ;;
  esac
fi
[ $bad = 0 ] && echo "version $V" || exit 1
