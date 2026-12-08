#!/usr/bin/env bash
# Is a truncated pipeline transparent to the stages it keeps?
#
# Skipping the cliff/decor block and the mesh tail is only worth anything if the stages BEFORE the cut
# produce byte-identical output either way. If they don't, a seed search built on truncation ships
# false positives — which is strictly worse than being slow, because it is invisible.
#
# The claim is structural: every monument, road, rail, cave and biome is placed at or before the cut,
# and nothing after can reach back and change it. This measures that claim instead of assuming it.
#
#   1. truncated prefix == full prefix, stage for stage    the claim
#   2. truncated == truncated                              truncation is deterministic
#   3. the gate actually skipped stages                    the control
#
# Without 3 a gate that silently failed to patch would pass 1 and 2 perfectly.
set -uo pipefail

MAPX="${MAPX:-/opt/mapx}"
SERVER_DIR="${SERVER_DIR:-$MAPX/steam}"
WORK="${WORK:-/tmp/truncation}"
SIZE="${SIZE:-1000}"
SEED="${SEED:-1337}"
KEEP="${KEEP:-0-50}"
GEN_TICKS="${GEN_TICKS:-300}"      # 2 s each
STALL_SECONDS="${STALL_SECONDS:-120}"

LOG="$SERVER_DIR/mapx-rerun/rerun.log"

rm -rf "$WORK"; mkdir -p "$WORK"
[ -x "$SERVER_DIR/RustDedicated" ] || { echo "no RustDedicated at $SERVER_DIR"; exit 1; }
[ -f "$SERVER_DIR/HarmonyMods/MapExplorer.Rerun.dll" ] || { echo "harness not deployed"; exit 1; }

# RustDedicated resolves RustDedicated_Data relative to the working directory; launched from
# anywhere else it exits before writing a line of log.
cd "$SERVER_DIR" || exit 1

plain() { tr -d '\0' < "${1:-$LOG}" 2>/dev/null; }

# See validate-restore.sh: some seeds wedge in ocean patrol path generation and never return, so a
# stalled run is watched for by log growth rather than waited out on the clock.
wait_for() {
    local pattern=$1 ticks=$2 pid=$3 watch=$4
    local last=-1 idle=0 now
    for _ in $(seq 1 "$ticks"); do
        plain | grep -q "$pattern" && return 0
        if ! kill -0 "$pid" 2>/dev/null; then
            sleep 2
            plain | grep -q "$pattern" && return 0
            return 2
        fi
        now=$(stat -c %s "$watch" 2>/dev/null || echo 0)
        if [ "$now" = "$last" ]; then
            idle=$((idle + 2)); [ "$idle" -ge "$STALL_SECONDS" ] && return 3
        else
            idle=0; last=$now
        fi
        sleep 2
    done
    return 1
}

# Runs one generation and leaves its per-stage sequence in $WORK/<tag>.seq. $1 empty = ungated.
SECONDS_TAKEN=""
STAGE_COUNT=""
generate() {
    local spec=$1 tag=$2
    echo "== $tag (MAPX_STAGES=${spec:-<all>}) =="

    # A saved proceduralmap.<size>.<seed>.map makes the next boot load instead of generate, which
    # would compare a truncated run against a cached one. Cost the CRIU work a day; see ../README.md.
    rm -rf "$SERVER_DIR/mapx-rerun" "$SERVER_DIR/server/mapx-$tag"

    # Every wait and every digest below is a grep against $LOG. A log left over from an earlier run
    # already contains DONE, so a failed rm here does not degrade the test — it makes every run
    # "finish" instantly against stale output. Caught exactly that, root-owned, on the first attempt.
    [ -e "$LOG" ] && { echo "  FAIL: $LOG survived the wipe — run as its owner ($(stat -c %U "$LOG"))"; return 1; }

    env -u MAPX_BARRIER -u MAPX_RERUN MAPX_HASH=1 MAPX_RERUN_STAGEHASH=1 MAPX_STAGES="$spec" \
        ./RustDedicated -batchmode -nographics -logfile "$WORK/$tag.server.log" \
        +server.identity "mapx-$tag" +server.seed "$SEED" +server.worldsize "$SIZE" \
        +server.level "Procedural Map" +server.autouploadmap false +server.autouploadmapimages false \
        > /dev/null 2>&1 &
    local pid=$!

    wait_for "DONE" "$GEN_TICKS" "$pid" "$WORK/$tag.server.log"
    local rc=$?
    kill -9 "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
    if plain "$WORK/$tag.server.log" | grep 'uploaded to backend'; then
        echo "  FAIL: the server uploaded to Facepunch's backend despite +server.autouploadmap(images) false"
        return 1
    fi
    if [ $rc -ne 0 ]; then
        echo "  FAIL rc=$rc — last generation steps:"
        grep -E '^\[[0-9.]+s\]' "$WORK/$tag.server.log" 2>/dev/null | tail -6 | sed 's/^/    /'
        return 1
    fi

    cp "$LOG" "$WORK/$tag.rerun.log" 2>/dev/null
    plain "$WORK/$tag.rerun.log" | grep -o 'sequence: .*' | tail -1 | cut -d' ' -f2- | tr ' ' '\n' \
        | grep -v '^$' > "$WORK/$tag.seq"

    SECONDS_TAKEN=$(plain "$WORK/$tag.rerun.log" | grep -o 'seconds=[0-9.]*' | tail -1 | cut -d= -f2)
    STAGE_COUNT=$(wc -l < "$WORK/$tag.seq")
    plain "$WORK/$tag.rerun.log" | grep -o 'GATE .*' | tail -1 | sed 's/^/  /'
    echo "  stages=$STAGE_COUNT seconds=$SECONDS_TAKEN"
    [ "$STAGE_COUNT" -gt 0 ] || { echo "  FAIL: no stage sequence recorded"; return 1; }
    sync; sleep 3
}

generate ""      "full"  || exit 1; FULL_S="$SECONDS_TAKEN"; FULL_N="$STAGE_COUNT"
generate "$KEEP" "trunc" || exit 1; TRUNC_S="$SECONDS_TAKEN"; TRUNC_N="$STAGE_COUNT"
generate "$KEEP" "trunc2" || exit 1

# ------------------------------------------------------------------ verdict
echo
echo "================ verdict ================"
printf 'full       %3s stages  %6ss\n' "$FULL_N" "$FULL_S"
printf 'truncated  %3s stages  %6ss\n' "$TRUNC_N" "$TRUNC_S"
echo

fails=0
pass() { echo "PASS  $1"; }
fail() { echo "FAIL  $1"; fails=$((fails+1)); }

# The truncated run is the shorter one, so the full run is cut to its length. Fewer than $KEEP
# implies some stage's own ShouldRun declined independently of the gate — not an error, but it means
# the gate index and the stage index are not the same number, so both counts are reported above.
head -n "$TRUNC_N" "$WORK/full.seq" > "$WORK/full.head"
if diff -q "$WORK/trunc.seq" "$WORK/full.head" >/dev/null 2>&1; then
    pass "1. truncated prefix is identical to the full run, all $TRUNC_N stages"
else
    fail "1. truncated prefix diverges from the full run"
    echo "     first divergence:"
    diff "$WORK/full.head" "$WORK/trunc.seq" | head -6 | sed 's/^/       /'
fi

if diff -q "$WORK/trunc.seq" "$WORK/trunc2.seq" >/dev/null 2>&1; then
    pass "2. truncation is deterministic"
else
    fail "2. two truncated runs disagree"
fi

if [ "$TRUNC_N" -lt "$FULL_N" ]; then
    pass "3. control — the gate skipped $((FULL_N - TRUNC_N)) stages"
else
    fail "3. control — the gate skipped nothing, so 1 and 2 pass vacuously"
fi

echo
if [ "$fails" -eq 0 ]; then
    awk -v f="$FULL_S" -v t="$TRUNC_S" 'BEGIN{
        if (t > 0) printf "RESULT: PASS — truncation is transparent; %.1fs -> %.1fs, %.2fx faster (%.0f%% saved)\n",
            f, t, f/t, 100*(f-t)/f
        else print "RESULT: PASS — truncation is transparent"
    }'
else
    echo "RESULT: FAIL — $fails assertion(s) failed"
fi
echo "logs under $WORK"
exit "$fails"
