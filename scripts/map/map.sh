#!/usr/bin/env bash
# One command from (size, seed) to the map open in the viewer: preflight, generate, serve, open.
#
#   scripts/map/map.sh SIZE SEED
#
# OUT (default <tree>/maps) receives SIZE-SEED.map. MAP_PORT (8765) serves it with CORS; the viewer's
# vite dev server (5173, started here if nothing answers) opens it via ?map=<url>. Ctrl+C stops
# both. Inputs resolve as `worldgen doctor` prints them — docs/guides/QUICKSTART.md.
set -eu
SIZE=${1:?usage: map.sh SIZE SEED} SEED=${2:?usage: map.sh SIZE SEED}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/paths.sh"
# artefacts/ and bakes/ are ignored, so a worktree may have neither: fall back to the main tree's.
MAIN_TREE=$(dirname "$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir)")
pick() { if [ -d "$ROOT/$1" ]; then echo "$ROOT/$1"; else echo "$MAIN_TREE/$1"; fi; }
export MAPX_ARTEFACTS=${MAPX_ARTEFACTS:-$(pick artefacts)}
export MAPX_BAKES=${MAPX_BAKES:-$(pick bakes)}
OUT=${OUT:-$ROOT/maps}
PORT=${MAP_PORT:-8765}
VIEWER=${MAPX_VIEWER:-$MAIN_TREE/../viewer/web}
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) PY="py -3" EXE=.exe ;; *) PY=python3 EXE= ;; esac

cargo build --release -q --manifest-path "$ROOT/worldgen/Cargo.toml" --bin worldgen
BIN=$ROOT/worldgen/target/release/worldgen$EXE
"$BIN" doctor --size "$SIZE" || { echo "map: fix the MISSING lines above first"; exit 2; }

mkdir -p "$OUT"
FILE=$SIZE-$SEED.map LOG=$OUT/$SIZE-$SEED.log
echo "generating $SIZE/$SEED -> $OUT/$FILE (log $LOG)"
# --partial: order-1 ProcessProceduralObjects is NEEDS on every world, so it is required; NEEDS rows print below.
"$BIN" generate --seed "$SEED" --size "$SIZE" --threads 0 --partial --out "$OUT/$FILE" > "$LOG" 2>&1 \
  || { tail -20 "$LOG"; echo "map: generate failed — full log $LOG"; exit 1; }
grep -E 'ran, |emit:|NEEDS' "$LOG" | cut -c1-160 || true

up() { curl -s -o /dev/null --max-time 2 "$1"; }
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT INT TERM
$PY "$ROOT/scripts/map/serve.py" "$OUT" "$PORT" & pids+=($!)
if ! up http://localhost:5173/; then
  [ -d "$VIEWER/node_modules" ] || (cd "$VIEWER" && npm install --silent)
  [ -f "$VIEWER/src/wasm/rustmap_bg.wasm" ] || (cd "$VIEWER" && npm run wasm)
  (cd "$VIEWER" && npm run dev -- --port 5173 --strictPort) & pids+=($!)
  for _ in $(seq 60); do up http://localhost:5173/ && break; sleep 1; done
fi
up "http://localhost:$PORT/$FILE" || { echo "map: nothing served at :$PORT"; exit 1; }

URL="http://localhost:5173/?map=http://localhost:$PORT/$FILE"
echo "open $URL   (Ctrl+C stops the servers)"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) cmd //c start "" "$URL" ;;
  Darwin) open "$URL" ;;
  *) xdg-open "$URL" >/dev/null 2>&1 || true ;;
esac
wait
