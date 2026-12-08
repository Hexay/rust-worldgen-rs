#!/usr/bin/env bash
# Capture the game's .map for every mapcheck row (scripts/verify/mapcheck.sh) at the installed build,
# and file each under traces/mapcheck-refs/<build>-<size>-<seed>.map. Rows whose schedule trace
# already exists are skipped, so a re-run only fills gaps. Serial: one server at a time.
#
#   RUST_SERVER_DIR=<install> scripts/capture/mapcheck-refs.sh [size/seed ...]
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/bake/bake-env.sh"
ROWS=${*:-"1000/12345 4500/1337 2000/777 3000/31337 3500/2024 4500/4242 4500/98765 4500/555 6000/1337 1000/6"}
REFS=$MAPX_TRACES/mapcheck-refs
mkdir -p "$REFS"

for row in $ROWS; do
  size=${row%/*} seed=${row#*/}
  world=$PORT_BUILD-$size-$seed
  if [ -f "$REFS/$world.map" ]; then echo "$row  have"; continue; fi
  # The full corpus traces own <world>; a map-only capture beside them takes a suffix.
  name=$world; [ -d "$MAPX_TRACES/$world" ] && name=$world-map
  if [ ! -d "$MAPX_TRACES/$name" ]; then
    pwsh -NoProfile -File "$ROOT/scripts/capture/probe-run.ps1" -Seed "$seed" -Size "$size" -MapOnly \
      -Name "$name" -ServerDir "$RUST_SERVER_DIR" -TimeoutMinutes 120 > "$REFS/$world.log" 2>&1
    [ "$ROOT/traces" -ef "$MAPX_TRACES" ] || mv "$ROOT/traces/$name" "$ROOT/traces/$name-server.log" "$MAPX_TRACES/" 2>/dev/null
  fi
  map=$(ls "$MAPX_TRACES/$name"/proceduralmap.*.map 2>/dev/null | head -1)
  if [ -n "$map" ]; then cp "$map" "$REFS/$world.map" && echo "$row  captured"; else echo "$row  FAILED — $REFS/$world.log"; fi
done
