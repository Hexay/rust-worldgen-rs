#!/usr/bin/env bash
# The full regression sweep: verify.ps1's blame table against every reference trace, with the
# bakes wired in. Every row runs even when one fails; the last lines are one tally per row.
#
#   scripts/verify/verify-all.sh            # BAKE/PROFILE as in inputs.sh
#
# Read the tally, not the exit code (non-zero when any row failed). Every row is a PORT_BUILD
# capture (port-build.env); `scripts/verify/mapcheck.sh` is the end-to-end check.
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/verify/inputs.sh"
need_traces "$PORT_BUILD-1000-12345"

tallies=()
row() {
  local trace=$PORT_BUILD-$1; shift
  echo "===== $trace"
  [ -d "$T/$trace" ] || { tallies+=("$(printf '%-24s NO TRACE — not captured' "$trace")"); fail=1; return; }
  local out
  out=$(pwsh -NoProfile -File "$ROOT/scripts/verify/verify.ps1" -Trace "$T/$trace" -CargoProfile "$PROFILE" "$@" 2>&1)
  echo "$out"
  local build
  build=$(echo "$out" | grep -oE 'build [0-9]+' | head -1)
  local tally
  tally=$(echo "$out" | grep -E '[0-9]+ passed' | tail -1)
  # A row that died before its tally must not read as a row with nothing failed.
  [ -n "$tally" ] || { tally="NO TALLY — verify.ps1 did not finish"; fail=1; }
  tallies+=("$(printf '%-24s %-12s %s' "$trace" "${build:-build ?}" "$tally")")
}
fail=0

cd "$ROOT" || exit 2
# -Full -PlacementMatrix '*': all 92 stages, monument draw/score streams, decor and monument rules,
# dungeon{,rules}.json from one run, env volumes, procobj-alpha.bin. Size 1000 has no rivers or rails.
row 1000-12345 -Seed 12345 -Size 1000
# -AllStages -PlacementMatrix '*': rivers, rails and the size-dependent branches; landmarks carry
# $worldPosition. No rules of its own — monument rules resolve same-procgen first to the 1000 trace.
row 4500-1337 -Seed 1337 -Size 4500
# -AllStages at 3000, the size whose wide-evaluated erosion cell area differs from an f32 one.
row 3000-31337-all -Seed 31337 -Size 3000
# Default profile: erosion iteration hashes at 3000, so a cell-area regression names its iteration.
row 3000-31337-erosion -Seed 31337 -Size 3000
# -DungeonGrid at 2000: dungeon.json carries the underwater lab's GenerateDungeonBase entrance.
row 2000-777-dungeon -Seed 777 -Size 2000
# The GJK oracle belongs to no seed or size — the pairs are designed, not sampled; only
# OBB.SqrDistance scores here.
row gjk-witness -Seed 1337 -Size 4500

echo
echo "===== TALLY"
printf '%s\n' "${tallies[@]}"
printf '%s\n' "${tallies[@]}" | grep -qE '[1-9][0-9]* failed' && fail=1
exit $fail
