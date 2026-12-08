#!/usr/bin/env bash
# Round-trips every .map on this machine through the port's writer. One line per file: EXACT, a
# byte offset, or SHORT for a file the game never finished writing.
#
#   scripts/verify/mapsweep.sh [server-dir]   # PROFILE picks the binary (default release)
set -u

. "$(dirname "$0")/../paths.sh"
ROOT=${1:-$RUST_SERVER_DIR/server}
BIN=$(dirname "$0")/../../worldgen/target/${PROFILE:-release}/worldgen-lab.exe

find "$ROOT" -name '*.map' -type f | sort | while read -r map; do
  out=$("$BIN" mapfile --input "$map" 2>&1)
  if grep -q 'round trip *EXACT' <<<"$out"; then
    verdict=EXACT
  elif grep -q 'short by' <<<"$out"; then
    verdict="SHORT $(grep -o 'short by at least [0-9]*' <<<"$out" | grep -o '[0-9]*') bytes"
  else
    verdict=$(grep -E 'round trip|UNREADABLE' <<<"$out" | head -1)
  fi
  printf '%-12s %s\n' "$verdict" "${map#"$ROOT"/}"
done
