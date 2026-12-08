#!/usr/bin/env bash
# Trace-free `worldgen generate` with every baked library wired in. Prints the board, not the walk;
# the full log is left beside it.
#
#   scripts/bake/generate.sh SEED SIZE SCHEDULE-TRACE RULES-TRACE [ASSET-RULES-JSON] [MONUMENTS-JSON]
#
# SCHEDULE-TRACE and RULES-TRACE are directory names under $MAPX_TRACES (bake-env.sh: the main
# tree's traces/), e.g. `1337 4500 <build>-4500-1337 <build>-1000-12345`. The rules trace is also pinned
# with MAPX_RULES_TRACE: without it the lookup falls to the alphabetically-first sibling, which is
# often another build. BAKE overrides the library directory (bake-env.sh); PROFILE the binary (default release).
set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
SEED=$1 SIZE=$2 SCHEDULE=$3 RULES=$4 ASSETS=${5:-} MONUMENTS=${6:-}
. "$ROOT/scripts/bake/bake-env.sh" || exit 2
T=$MAPX_TRACES
export MAPX_RULES_TRACE=$T/$RULES
[ -n "$ASSETS" ] && export MAPX_ASSET_RULES=$ASSETS
[ -n "$MONUMENTS" ] && export MAPX_MONUMENTS=$MONUMENTS

LOG=${LOG:-$T/generate-$SEED-$SIZE.log}
"$ROOT/worldgen/target/${PROFILE:-release}/worldgen.exe" generate --seed "$SEED" --size "$SIZE" \
  --schedule "$T/$SCHEDULE" --rules "$T/$RULES" --snapshots "$T/$SCHEDULE/snapshots" \
  ${OUT:+--out "$OUT"} > "$LOG" 2>&1
code=$?
echo "bake $(basename "$BAKE")  log $LOG  exit $code"
grep -E 'ran, |first divergence|emit' "$LOG"
grep -o 'NEEDS  .\{0,110\}' "$LOG" | sort | uniq -c
exit $code
