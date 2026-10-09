#!/usr/bin/env bash
# The end-to-end check: generate each reference (seed, size) trace-free and compare the emitted .map
# record by record against the game's own file for the same build. Per-stage boards never compare
# prefab records or path order; this does.
#
#   scripts/verify/mapcheck.sh             # BIN/LAB override the binaries; traces/bakes as in bake-env.sh
#
# Rows: build seed size schedule-trace rules-trace asset-rules-trace. The game's map for each row is
# traces/mapcheck-refs/<build>-<size>-<seed>.map — copied out of the server dir, which a new run
# overwrites. Prints one verdict line per row; exit is non-zero when any row is not bit-exact.
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/bake/bake-env.sh" || exit 2
T=$MAPX_TRACES
BIN=${BIN:-$ROOT/worldgen/target/release/worldgen.exe}
LAB=${LAB:-$ROOT/worldgen/target/release/worldgen-lab.exe}
OUT=$T/mapcheck
mkdir -p "$OUT"

verdicts=()
fail=0
check() {
  local build=$1 seed=$2 size=$3 schedule=$4 rules=$5 assets=$6
  local ref=$T/mapcheck-refs/$build-$size-$seed.map ours=$OUT/$build-$size-$seed.map
  [ -f "$ref" ] || { verdicts+=("$size/$seed  NO REFERENCE ($ref)"); fail=1; return; }
  local log=$OUT/$build-$size-$seed.log
  # A row must never score the map a previous run left behind.
  rm -f "$ours"
  MAPX_RULES_TRACE=$T/$rules MAPX_ASSET_RULES=$T/$assets/assetrules.json "$BIN" generate --seed "$seed" --size "$size" --threads 0 --partial \
    --schedule "$T/$schedule" --rules "$T/$rules" --out "$ours" > "$log" 2>&1
  local status=$?
  echo "===== $size/$seed (build $build)"
  if [ $status -ne 0 ] || [ ! -s "$ours" ]; then verdicts+=("$size/$seed  GENERATE FAILED (exit $status — $log)"); fail=1; return; fi
  if grep -q 'STALE BINARY' "$log"; then verdicts+=("$size/$seed  STALE BINARY — cargo build --release first"); fail=1; return; fi
  local compare
  compare=$("$LAB" mapfile --input "$ours" --truth "$ref" 2>&1 | sed -n '/compare: ours/,/round trip/p')
  echo "$compare"
  echo "$compare" | grep -q 'round trip' || { verdicts+=("$size/$seed  COMPARE FAILED (no verdict from worldgen-lab mapfile)"); fail=1; return; }
  local bad
  bad=$(echo "$compare" | grep -vE 'compare: ours|round trip|EXACT' | grep -cE '^    [a-z]')
  if [ "$bad" -eq 0 ]; then verdicts+=("$size/$seed  BIT-EXACT"); else verdicts+=("$size/$seed  $bad differing sections"); fail=1; fi
}

check 25675327 12345 1000 25675327-1000-12345 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 1337 4500 25675327-4500-1337 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 777 2000 25675327-2000-777 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 31337 3000 25675327-3000-31337 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 2024 3500 25675327-3500-2024 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 4242 4500 25675327-4500-4242 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 98765 4500 25675327-4500-98765 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 555 4500 25675327-4500-555 25675327-1000-12345 25675327-4500-1337-assetrules
check 25675327 1337 6000 25675327-6000-1337 25675327-1000-12345 25675327-4500-1337-assetrules

echo
echo "===== MAPCHECK"
printf '%s\n' "${verdicts[@]}"
exit $fail
