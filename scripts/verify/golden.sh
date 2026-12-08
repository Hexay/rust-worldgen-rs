#!/usr/bin/env bash
# Behaviour-preservation gate for refactors: the port's output must not change by a single bit.
#
#   scripts/verify/golden.sh record    # snapshot the current binary's output as the golden set
#   scripts/verify/golden.sh check     # re-run and diff against it; exit non-zero on any difference
#
# Covers generate's .map for every mapcheck row (fixed timestamp, so bytes are comparable) and the
# chain verdict table with timings stripped. BIN/PROFILE pick the binary (inputs.sh).
# GOLDEN_GEN_ARGS is appended to every generate call (word-split), e.g. "--custom vanilla.json":
# a settings file that must change nothing is gated by `check` with it set.
set -u
MODE=${1:-check}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/verify/inputs.sh"
need_traces "$RULES" "$MONUMENT_RULES" "$ASSETS"
GOLD=$T/golden
[ "$MODE" = record ] || [ -f "$GOLD/maps.sha256" ] || { echo "no golden set in $GOLD — task golden:record first" >&2; exit 2; }
OUT=$(mktemp -d)
mkdir -p "$GOLD"

gen() {
  local seed=$1 size=$2
  local name=$size-$seed.map
  MAPX_RULES_TRACE=$T/$MONUMENT_RULES MAPX_ASSET_RULES=$T/$(assets_for "$size")/assetrules.json "$BIN" generate --seed "$seed" --size "$size" --threads 0 --partial \
    --timestamp 0 --schedule "$T/$PORT_BUILD-$size-$seed" --rules "$T/$RULES" --out "$OUT/$name" ${GOLDEN_GEN_ARGS:-} \
    > "$OUT/$name.log" 2>&1 || { echo "generate $size/$seed failed — see $OUT/$name.log"; exit 2; }
  (cd "$OUT" && sha256sum "$name") >> "$OUT/maps.sha256"
}

# The cheap rows of scripts/verify/mapcheck.sh; 3500/2024 is left to mapcheck, at ~45 s a row.
gen 12345 1000
gen 1337 4500
gen 777 2000
gen 31337 3000

# Timings vary run to run; everything else in the table must not.
"$BIN" chain --trace "$T/$RULES" --size 1000 2>&1 \
  | sed -E 's/[0-9]+(\.[0-9]+)? ?(ns|µs|us|ms|s)\b/<t>/g' > "$OUT/chain.txt"

if [ "$MODE" = record ]; then
  grep -q 'STALE BINARY' "$OUT/chain.txt" && { echo "refusing to record: the binary predates its source — rebuild"; exit 2; }
  cp "$OUT/maps.sha256" "$OUT/chain.txt" "$GOLD/"
  git -C "$ROOT" rev-parse HEAD > "$GOLD/COMMIT"
  echo "golden recorded at $(cat "$GOLD/COMMIT") into $GOLD"
  rm -rf "$OUT"
  exit 0
fi

fail=0
diff "$GOLD/maps.sha256" "$OUT/maps.sha256" > /dev/null || { echo "MAPS DIFFER:"; diff "$GOLD/maps.sha256" "$OUT/maps.sha256"; fail=1; }
diff "$GOLD/chain.txt" "$OUT/chain.txt" > "$OUT/chain.diff" || { echo "CHAIN DIFFERS (first 20 lines of $OUT/chain.diff):"; head -20 "$OUT/chain.diff"; fail=1; }
[ $fail -eq 0 ] && { echo "GOLDEN: identical to $(cat "$GOLD/COMMIT")"; rm -rf "$OUT"; } || echo "GOLDEN: DIFFERS from $(cat "$GOLD/COMMIT") — outputs kept in $OUT"
exit $fail
