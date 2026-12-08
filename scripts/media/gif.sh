#!/usr/bin/env bash
# The README's generation GIF: generate one world with stage-boundary dumps, then render them.
#
#   scripts/media/gif.sh [SIZE] [SEED]        (default 3000 31337; writes docs/media/generation.gif)
#
# Needs what `task map` needs (`worldgen doctor`). The dumps (~90 MB per stage at 3000) go to a temp
# dir that is removed afterwards; FRAMES=DIR keeps a PNG per frame for inspection.
set -eu
SIZE=${1:-3000} SEED=${2:-31337}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/paths.sh"
# artefacts/ and bakes/ are ignored, so a worktree may have neither: fall back to the main tree's.
MAIN_TREE=$(dirname "$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir)")
pick() { if [ -d "$ROOT/$1" ]; then echo "$ROOT/$1"; else echo "$MAIN_TREE/$1"; fi; }
export MAPX_ARTEFACTS=${MAPX_ARTEFACTS:-$(pick artefacts)}
export MAPX_BAKES=${MAPX_BAKES:-$(pick bakes)}
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) PY="py -3" EXE=.exe ;; *) PY=python3 EXE= ;; esac
RENDER="$ROOT/scripts/media/render-gif.py"

# Release, not fast: the GIF's timer shows the stage times this run measures.
cargo build --release -q --manifest-path "$ROOT/worldgen/Cargo.toml" --bin worldgen
DUMP=$(mktemp -d)
trap 'rm -rf "$DUMP"' EXIT
MAPX_BOUNDARY_DUMP=$DUMP MAPX_BOUNDARY_ORDERS=$($PY "$RENDER" --orders) \
  "$ROOT/worldgen/target/release/worldgen$EXE" generate --seed "$SEED" --size "$SIZE" --threads 0 --partial > "$DUMP/generate.log" 2>&1 \
  || { tail -20 "$DUMP/generate.log"; echo "gif: generate failed"; exit 1; }
$PY "$RENDER" --dump "$DUMP" --size "$SIZE" --seed "$SEED" --out "$ROOT/docs/media/generation.gif" ${FRAMES:+--frames "$FRAMES"}
