#!/usr/bin/env bash
# Does a CRIU restore generate the RIGHT map, or merely a map?
#
# feasibility.sh proved the restored process comes back alive and reaches the barrier. That is a
# liveness claim, not a correctness one. A restored image is still a reused process — it just reuses
# a state no prior generation dirtied. If warmup captured anything seed-dependent before the barrier,
# every seed generated from that image silently carries the image seed's fingerprint, and the symptom
# is a wrong map rather than a crash.
#
# Four assertions, of which the last is the one that makes the other three mean anything:
#
#   1. restore + seed B  ==  cold boot seed B     the claim
#   2. restore + seed B  ==  restore + seed B     restore is repeatable
#   3. restore + seed A  ==  cold boot seed A     holds for a second seed, including the image's own
#   4. restore + seed A  !=  restore + seed B     the control — the instrument can report a difference
#
# Without 4, a harness that emitted a constant digest would pass 1-3 vacuously.
set -uo pipefail

MAPX="${MAPX:-/opt/mapx}"
SERVER_DIR="${SERVER_DIR:-$MAPX/steam}"
WORK="${WORK:-/tmp/criu-validate}"
SIZE="${SIZE:-1000}"
SEED_A="${SEED_A:-1337}"   # baked into the image at boot
SEED_B="${SEED_B:-7777}"   # only ever injected after restore; 4242 wedges at size 1000, see explain()
GEN_TICKS="${GEN_TICKS:-300}"      # 2 s each
STALL_SECONDS="${STALL_SECONDS:-120}"

LOG="$SERVER_DIR/mapx-rerun/rerun.log"
SEED_FILE="$SERVER_DIR/mapx-rerun/seed"
EXE="$SERVER_DIR/RustDedicated"
IMG="$WORK/img"

DUMP_OPTS="--shell-job --leave-stopped --tcp-close --file-locks"
RESTORE_OPTS="--shell-job --tcp-close"

rm -rf "$WORK"; mkdir -p "$WORK"
# A saved proceduralmap.<size>.<seed>.map makes a later boot load instead of generate. Different
# identities already keep the runs apart, but a stale map from an earlier attempt would not.
rm -rf "$SERVER_DIR/server/mapx-cold-a" "$SERVER_DIR/server/mapx-cold-b" "$SERVER_DIR/server/mapx-barrier"
command -v criu >/dev/null || { echo "criu not installed"; exit 1; }
[ -x "$EXE" ] || { echo "no RustDedicated at $EXE"; exit 1; }
[ -f "$SERVER_DIR/HarmonyMods/MapExplorer.Rerun.dll" ] || { echo "harness not deployed"; exit 1; }

# See feasibility.sh: a zombie still owns its PID, and CRIU cannot restore onto an occupied PID.
reap() {
    [ -z "${1:-}" ] && return 0
    kill -9 "$1" 2>/dev/null || true
    wait "$1" 2>/dev/null || true
    for _ in $(seq 1 50); do kill -0 "$1" 2>/dev/null || break; sleep 0.1; done
}

# Every open file's size is recorded in the image, and restore refuses if it no longer matches
# ("File ... has bad size"). Both logs the process holds open must therefore go back to their exact
# dump-time length before each restore — which conveniently also drops the previous restore's output,
# since the fd resumes at exactly that offset.
LOG_SIZE=0
SRV_SIZE=0
rewind_logs() {
    truncate -s "$LOG_SIZE" "$LOG" 2>/dev/null || true
    truncate -s "$SRV_SIZE" "$WORK/barrier.server.log" 2>/dev/null || true
}
plain() { tr -d '\0' < "${1:-$LOG}" 2>/dev/null; }

# Since 26139947 a boot publishes the map to files.facepunch.com unless both upload convars are off.
NO_UPLOAD=(+server.autouploadmap false +server.autouploadmapimages false)
uploaded() {
    plain "$1" | grep 'uploaded to backend' || return 1
    echo "  FAIL: the server uploaded to Facepunch's backend despite +server.autouploadmap(images) false"
}

# 0 match, 1 timeout, 2 process died, 3 stalled. These need different reporting, and collapsing them
# cost a diagnosis already: a stalled seed looked identical to a broken harness.
#
# Stall detection watches the server log rather than the clock. Generation is ~25 s at size 1000, but
# some seeds wedge in ocean patrol path generation and never return — waiting out a fixed timeout for
# those turns a 4-minute answer into a 15-minute one.
wait_for() {
    local pattern=$1 ticks=$2 pid=${3:-} watch=${4:-}
    local last=-1 idle=0 now
    for _ in $(seq 1 "$ticks"); do
        plain | grep -q "$pattern" && return 0
        if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
            sleep 2
            plain | grep -q "$pattern" && return 0
            return 2
        fi
        if [ -n "$watch" ]; then
            now=$(stat -c %s "$watch" 2>/dev/null || echo 0)
            if [ "$now" = "$last" ]; then
                idle=$((idle + 2))
                [ "$idle" -ge "$STALL_SECONDS" ] && return 3
            else
                idle=0; last=$now
            fi
        fi
        sleep 2
    done
    return 1
}

explain() {
    case $1 in
        2) echo "  FAIL: process died before finishing — tail of $2:"; tail -6 "$2" | sed 's/^/    /' ;;
        3) echo "  STALLED: no log output for ${STALL_SECONDS}s — last generation steps:"
           grep -E '^\[[0-9.]+s\]' "$2" 2>/dev/null | tail -6 | sed 's/^/    /'
           echo "    (a seed that wedges here does so with the harness inert too — pick another SEED_B)" ;;
        *) echo "  FAIL: timed out — last generation steps in $2:"
           grep -E '^\[[0-9.]+s\]' "$2" 2>/dev/null | tail -6 | sed 's/^/    /' ;;
    esac
}

# Unity holds ~2.5 GB at peak and this box has under 8 GB; give the previous process time to be
# reclaimed rather than racing the next boot against it.
settle() { sync; echo 3 > /proc/sys/vm/drop_caches 2>/dev/null || true; sleep 3; }

# The seed is matched rather than the last line taken: a stale line surviving in the log would
# otherwise be read as this run's result.
field() { plain "$1" | grep "WORLD seed=$2 " | tail -1 | grep -o "$3=[^ ]*" | cut -d= -f2; }

# Runs one generation to completion and leaves its digest in $DIGEST. Diagnostics go to stdout, so
# the caller must not capture this in a subshell.
DIGEST=""
harvest() {
    local seed=$1 tag=$2 pid=${3:-}
    cp "$LOG" "$WORK/$tag.rerun.log" 2>/dev/null
    local d t p s
    d=$(field "$WORK/$tag.rerun.log" "$seed" digest)
    t=$(field "$WORK/$tag.rerun.log" "$seed" trustworthy)
    p=$(field "$WORK/$tag.rerun.log" "$seed" prefabs)
    s=$(plain "$WORK/$tag.rerun.log" | grep -o 'STATE .*' | tail -1)
    reap "$pid"
    echo "  digest=$d trustworthy=$t prefabs=$p"
    echo "  $s"
    if [ "$t" != "True" ] || [ -z "$d" ]; then
        echo "  FAIL: $tag produced no trustworthy digest"
        return 1
    fi
    DIGEST="$d"
}

cd "$SERVER_DIR"

# ------------------------------------------------------------------ ground truth: two cold boots
cold_boot() {
    local seed=$1 tag=$2
    echo "== cold boot seed=$seed =="
    rm -rf "$SERVER_DIR/mapx-rerun"
    env -u MAPX_BARRIER -u MAPX_RERUN MAPX_HASH=1 \
        ./RustDedicated -batchmode -nographics -logfile "$WORK/$tag.server.log" \
        +server.identity "mapx-$tag" +server.seed "$seed" +server.worldsize "$SIZE" \
        +server.level "Procedural Map" "${NO_UPLOAD[@]}" > "$WORK/$tag.stdout" 2>&1 &
    local pid=$!
    wait_for "DONE" "$GEN_TICKS" "$pid" "$WORK/$tag.server.log"
    local rc=$?
    if [ $rc -ne 0 ]; then
        explain $rc "$WORK/$tag.server.log"
        reap "$pid"; settle; return 1
    fi
    if uploaded "$WORK/$tag.server.log"; then reap "$pid"; settle; return 1; fi
    harvest "$seed" "$tag" "$pid"
    local hrc=$?
    settle
    return $hrc
}

cold_boot "$SEED_A" "cold-a" || exit 1; COLD_A="$DIGEST"
cold_boot "$SEED_B" "cold-b" || exit 1; COLD_B="$DIGEST"

if [ "$COLD_A" = "$COLD_B" ]; then
    echo "FAIL: the two cold boots agree — the digest does not depend on the seed, so nothing below could mean anything"
    exit 1
fi
echo "cold ground truth: $SEED_A=$COLD_A  $SEED_B=$COLD_B"
echo

# ------------------------------------------------------------------ the image, baked with SEED_A
echo "== boot to barrier (image seed=$SEED_A) =="
settle
rm -rf "$SERVER_DIR/mapx-rerun"
export MAPX_BARRIER=1 MAPX_HASH=1 MAPX_BARRIER_FILE="$SEED_FILE"
unset MAPX_RERUN

# stdout goes to /dev/null, not a file: the checkpointed process keeps whatever fd it inherited, and
# CRIU records that file's size in the image. Anything else appending to it — this script's own
# output, for one — makes every later restore fail with "bad size". -logfile has the real output.
./RustDedicated -batchmode -nographics -logfile "$WORK/barrier.server.log" \
    +server.identity "mapx-barrier" +server.seed "$SEED_A" +server.worldsize "$SIZE" \
    +server.level "Procedural Map" "${NO_UPLOAD[@]}" > /dev/null 2>&1 &
BPID=$!

wait_for "BARRIER READY" 180 "$BPID" || { echo "FAIL: never parked"; reap "$BPID"; exit 1; }
echo "parked at pid $BPID; dumping"

# The pagemap-cache BUG on WSL2 is intermittent, so one failed dump is not a finding.
for attempt in 1 2 3; do
    rm -rf "$IMG"; mkdir -p "$IMG"
    if criu dump -t "$BPID" -D "$IMG" $DUMP_OPTS -v4 -o dump.log && [ -f "$IMG/inventory.img" ]; then
        echo "  dumped on attempt $attempt ($(du -sh "$IMG" | cut -f1))"
        break
    fi
    echo "  dump attempt $attempt failed: $(grep -m1 'Error' "$IMG/dump.log" 2>/dev/null | tail -c 120)"
    kill -0 "$BPID" 2>/dev/null || { echo "FAIL: dump killed the process; cannot retry"; exit 1; }
    [ "$attempt" = 3 ] && { echo "FAIL: dump failed three times"; reap "$BPID"; exit 1; }
done
LOG_SIZE=$(stat -c %s "$LOG" 2>/dev/null || echo 0)
SRV_SIZE=$(stat -c %s "$WORK/barrier.server.log" 2>/dev/null || echo 0)
cp "$WORK/barrier.server.log" "$WORK/barrier.server.log.atdump" 2>/dev/null
reap "$BPID"
echo

# ------------------------------------------------------------------ restore, inject, hash
# criu restore -d recreates the process at its original PID, so $BPID names it again each time.
restore_with() {
    local seed=$1 tag=$2
    echo "== restore, inject seed=$seed ($tag) =="
    rm -f "$SEED_FILE"
    rewind_logs

    if ! criu restore -D "$IMG" $RESTORE_OPTS -d -v4 -o restore.log; then
        echo "  FAIL: restore failed — $(grep -m1 'Error' "$IMG/restore.log" 2>/dev/null)"
        return 1
    fi

    sleep 3
    echo "$seed" > "$SEED_FILE"

    wait_for "DONE" "$GEN_TICKS" "$BPID" "$WORK/barrier.server.log"
    local rc=$?
    if [ $rc -ne 0 ]; then
        echo "  FAIL: never finished generating after restore"
        explain $rc "$WORK/barrier.server.log"
        reap "$BPID"; pkill -9 -x RustDedicated 2>/dev/null || true
        return 1
    fi
    harvest "$seed" "$tag" "$BPID"
    local rc=$?
    pkill -9 -x RustDedicated 2>/dev/null || true
    sleep 1
    uploaded "$WORK/barrier.server.log" && return 1
    return $rc
}

restore_with "$SEED_B" "restore-b1" || exit 1; R_B1="$DIGEST"
restore_with "$SEED_B" "restore-b2" || exit 1; R_B2="$DIGEST"
restore_with "$SEED_A" "restore-a"  || exit 1; R_A="$DIGEST"

# ------------------------------------------------------------------ verdict
echo
echo "================ verdict ================"
printf 'cold    seed=%-6s %s\n' "$SEED_A" "$COLD_A"
printf 'cold    seed=%-6s %s\n' "$SEED_B" "$COLD_B"
printf 'restore seed=%-6s %s\n' "$SEED_B" "$R_B1"
printf 'restore seed=%-6s %s  (repeat)\n' "$SEED_B" "$R_B2"
printf 'restore seed=%-6s %s\n' "$SEED_A" "$R_A"
echo

fails=0
check()    { if [ "$2" = "$3" ];  then echo "PASS  $1"; else echo "FAIL  $1  ($2 vs $3)"; fails=$((fails+1)); fi; }
check_ne() { if [ "$2" != "$3" ]; then echo "PASS  $1"; else echo "FAIL  $1  (both $2)"; fails=$((fails+1)); fi; }

check    "1. restore seed=$SEED_B matches cold boot" "$R_B1" "$COLD_B"
check    "2. restore is repeatable"                  "$R_B1" "$R_B2"
check    "3. restore seed=$SEED_A matches cold boot" "$R_A"  "$COLD_A"
check_ne "4. control — restores differ by seed"      "$R_A"  "$R_B1"

echo
if [ "$fails" -eq 0 ]; then
    echo "RESULT: PASS — snapshot/restore generates correct maps"
else
    echo "RESULT: FAIL — $fails assertion(s) failed; compare STAGES lines in $WORK/*.rerun.log"
fi
echo "logs under $WORK"
exit "$fails"
