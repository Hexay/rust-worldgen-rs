#!/usr/bin/env bash
# The end-to-end oracle for custom-settings captures (docs/guides/CUSTOM-GENERATOR.md "Oracle results"):
# generate each capture's (seed, size) with its own worldconfig.json and compare the emitted .map record
# by record against the game's .map in the trace. Also diffs the game's map against the vanilla
# reference for the same world, which must DIFFER — a switch that changed nothing proves nothing.
#
#   scripts/verify/customcheck.sh <build>-1000-12345-cfg-norivers [...]   # trace names under traces/
#
# Rows reuse mapcheck.sh's schedule/rules traces. BIN/LAB/PROFILE pick the binaries; OUT the work dir.
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/verify/inputs.sh"
[ $# -gt 0 ] || { echo "usage: customcheck.sh TRACE..." >&2; exit 2; }
need_traces "$RULES" "$MONUMENT_RULES" "$ASSETS" "$@"
OUT=${OUT:-$T/customcheck}
mkdir -p "$OUT"
verdicts=()
fail=0

# Names the sections `worldgen-lab mapfile` does not call EXACT ("" when none, "?" when it gave no
# verdict); the comparison block goes to stderr.
compare() {
  local block
  block=$("$LAB" mapfile --input "$1" --truth "$2" 2>&1 | sed -n '/compare: ours/,/round trip/p')
  echo "$block" >&2
  echo "$block" | grep -q 'round trip' || { echo '?'; return; }
  echo "$block" | grep -vE 'compare: ours|round trip|EXACT' | grep -E '^    [a-z]' | awk '{print $1}' | sort -u | paste -sd, -
}

for name in "$@"; do
  trace=$T/$name
  read -r seed size < <(py -3 -c "import json,sys; w=json.load(open(sys.argv[1],encoding='utf-8-sig')); print(w['seed'], w['size'])" "$trace/world.json" | tr -d '\r')
  ref=$(ls "$trace"/proceduralmap.*.map 2>/dev/null | head -1)
  cfg=$trace/worldconfig.json
  [ -f "$ref" ] && [ -f "$cfg" ] || { verdicts+=("$name  NO GAME MAP OR worldconfig.json"); fail=1; continue; }
  ours=$OUT/$name.map
  rm -f "$ours"
  schedule=$(ls -d "$T/$PORT_BUILD-$size"-* 2>/dev/null | grep -E -- "-$size-[0-9]+$" | head -1)
  MAPX_RULES_TRACE=$T/$MONUMENT_RULES MAPX_ASSET_RULES=$T/$(assets_for "$size")/assetrules.json \
    "$BIN" generate --seed "$seed" --size "$size" --threads 0 --partial --schedule "$schedule" \
    --rules "$T/$RULES" --world-config "$cfg" --out "$ours" > "$OUT/$name.log" 2>&1
  status=$?
  echo "===== $name ($size/$seed)"
  if [ $status -ne 0 ] || [ ! -s "$ours" ]; then verdicts+=("$name  GENERATE FAILED (exit $status — $OUT/$name.log)"); fail=1; continue; fi
  grep -q 'STALE BINARY' "$OUT/$name.log" && { verdicts+=("$name  STALE BINARY"); fail=1; continue; }
  py -3 "$ROOT/scripts/verify/custom_readback.py" "$trace" "${ours%.map}.settings.json" \
    || { verdicts+=("$name  READBACK DIFFERS — the port loaded another World.Config"); fail=1; continue; }
  bad=$(compare "$ours" "$ref")
  vanilla=$T/mapcheck-refs/$PORT_BUILD-$size-$seed.map
  control="no vanilla ref"
  if [ -f "$vanilla" ]; then
    moved=$(compare "$ref" "$vanilla" 2>/dev/null)
    control="game vs vanilla differ in: ${moved:-nothing — VACUOUS}"
  fi
  case $bad in
    '') verdicts+=("$name  BIT-EXACT  ($control)") ;;
    '?') verdicts+=("$name  COMPARE FAILED"); fail=1 ;;
    *) verdicts+=("$name  DIFFERS in $bad  ($control)"); fail=1 ;;
  esac
done
echo
echo "===== CUSTOMCHECK"
printf '%s\n' "${verdicts[@]}"
exit $fail
