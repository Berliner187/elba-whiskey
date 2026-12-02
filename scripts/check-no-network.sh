#!/bin/sh
# Usage: check-no-network.sh [path/to/elba-binary]
# Elba must contain no network code. Fails if a networking crate is in the dependency tree
# or if the sources touch sockets.
set -eu
cd "$(dirname "$0")/.."

banned='^(reqwest|hyper|hyper-util|ureq|curl|isahc|surf|attohttpc|tokio|async-std|smol|rustls|native-tls|openssl|openssl-sys|h2|quinn|tungstenite|trust-dns-resolver|hickory-resolver|windows-sys-net)$'
found=$(cargo tree --workspace --prefix none --edges normal,build --locked 2>/dev/null | awk '{print $1}' | sort -u | grep -E "$banned" || true)
if [ -n "$found" ]; then
  echo "network crates in the dependency tree:" >&2
  echo "$found" >&2
  exit 1
fi

if grep -rEn 'std::net|TcpStream|UdpSocket|TcpListener|libc::(socket|connect|getaddrinfo)' crates --include='*.rs' >/tmp/net-hits 2>/dev/null; then
  echo "socket code in the sources:" >&2
  cat /tmp/net-hits >&2
  exit 1
fi
# Strongest check, on the real binary: it may use a local socketpair (the terminal library
# uses one for signals) but must not import anything that can open a connection.
# Linux: ELF dynamic symbols. macOS: Mach-O undefined symbols (leading underscore).
if [ "${1:-}" != "" ]; then
  if ! command -v nm >/dev/null 2>&1; then
    echo "nm not found; cannot inspect $1" >&2
    exit 1
  fi
  if [ "$(uname)" = "Darwin" ]; then
    syms=$(nm -u "$1" | awk '{print $NF}')
  else
    syms=$(nm -D --undefined-only "$1" | awk '{print $2}')
  fi
  bad=$(echo "$syms" | sed 's/^_//; s/@.*//' | grep -E '^(socket|connect|bind|listen|accept|accept4|getaddrinfo|gethostbyname|gethostbyname2|getnameinfo)$' || true)
  if [ -n "$bad" ]; then
    echo "the binary imports networking functions:" >&2
    echo "$bad" >&2
    exit 1
  fi
fi
echo "ok: no network crates, no socket code${1:+, binary imports no networking functions}"
