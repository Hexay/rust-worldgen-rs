#!/usr/bin/env bash
# The end-to-end check: generate each reference (seed, size) trace-free and compare the emitted .map
# record by record against the game's own file for the same build. Per-stage boards never compare
# prefab records or path order; this does.
#
#   scripts/verify/mapcheck.sh             # BIN/LAB/PROFILE pick the binaries; traces/bakes as in inputs.sh
#   ARTEFACTS=1 scripts/verify/mapcheck.sh # no trace columns: generate reads artefacts/<build> alone
#
# Rows: seed size [schedule], all of build PORT_BUILD. The game's map for each row is
# traces/mapcheck-refs/<build>-<size>-<seed>.map — copied out of the server dir, which a new run
# overwrites. Schedule from <build>-<schedule, default size-seed>; rules as in inputs.sh. Prints one
# verdict line per row; exit is non-zero when any row is not bit-exact.
# OUT overrides where the maps and logs go (default traces/mapcheck, shared with every session);
# ONLY="3000/31337 4500/4242" runs just those rows.
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/verify/inputs.sh"
if [ -n "${ARTEFACTS:-}" ]; then need_traces mapcheck-refs; else need_traces mapcheck-refs "$RULES" "$MONUMENT_RULES" "$ASSETS"; fi
OUT=${OUT:-$T/mapcheck}
mkdir -p "$OUT"

verdicts=()
fail=0
check() {
  local seed=$1 size=$2
  local world=$PORT_BUILD-$size-$seed schedule=$PORT_BUILD-${3:-$size-$seed}
  [ -n "${ONLY:-}" ] && [[ " $ONLY " != *" $size/$seed "* ]] && return
  local ref=$T/mapcheck-refs/$world.map ours=$OUT/$world.map log=$OUT/$world.log
  [ -f "$ref" ] || { verdicts+=("$size/$seed  NO REFERENCE ($ref)"); fail=1; return; }
  # A row must never score the map a previous run left behind.
  rm -f "$ours"
  if [ -n "${ARTEFACTS:-}" ]; then
    MAPX_BUILD=$PORT_BUILD "$BIN" generate --seed "$seed" --size "$size" --threads 0 --partial --out "$ours" > "$log" 2>&1
  else
    [ -d "$T/$schedule" ] || { verdicts+=("$size/$seed  NO TRACE ($T/$schedule)"); fail=1; return; }
    MAPX_RULES_TRACE=$T/$MONUMENT_RULES MAPX_ASSET_RULES=$T/$(assets_for "$size")/assetrules.json "$BIN" generate --seed "$seed" --size "$size" --threads 0 --partial \
      --schedule "$T/$schedule" --rules "$T/$RULES" --out "$ours" > "$log" 2>&1
  fi
  local status=$?
  echo "===== $size/$seed (build $PORT_BUILD)"
  if [ $status -ne 0 ] || [ ! -s "$ours" ]; then verdicts+=("$size/$seed  GENERATE FAILED (exit $status — $log)"); fail=1; return; fi
  if grep -q 'STALE BINARY' "$log"; then verdicts+=("$size/$seed  STALE BINARY — cargo build --profile $PROFILE first"); fail=1; return; fi
  local compare
  compare=$("$LAB" mapfile --input "$ours" --truth "$ref" 2>&1 | sed -n '/compare: ours/,/round trip/p')
  echo "$compare"
  echo "$compare" | grep -q 'round trip' || { verdicts+=("$size/$seed  COMPARE FAILED (no verdict from worldgen-lab mapfile)"); fail=1; return; }
  local bad
  bad=$(echo "$compare" | grep -vE 'compare: ours|round trip|EXACT' | grep -cE '^    [a-z]')
  if [ "$bad" -eq 0 ]; then verdicts+=("$size/$seed  BIT-EXACT"); else verdicts+=("$size/$seed  $bad differing sections"); fail=1; fi
}

check 12345 1000
check 1337 4500
check 777 2000
check 31337 3000
check 2024 3500
check 4242 4500
check 98765 4500
check 555 4500
check 1337 6000
# No tunnel entrance (0 Dungeon prefabs). The schedule is per (build, size), so 12345's serves.
check 6 1000 1000-12345

echo
echo "===== MAPCHECK"
printf '%s\n' "${verdicts[@]}"
exit $fail
