#!/usr/bin/env bash
# Can CRIU checkpoint and restore the Rust dedicated server on this box?
#
# Escalates in three tiers so a failure names the layer that broke rather than just saying no:
#
#   1. a trivial shell loop        — is CRIU working at all here?
#   2. a threaded, JIT'd runtime   — does Mono's signal handling and thread set survive?
#   3. RustDedicated at the barrier — the real question
#
# Tier 3 needs MapExplorer.Rerun.dll deployed and MAPX_BARRIER=1; it parks the process immediately
# before stage 0, which is the only checkpoint worth taking (see ../README.md).
set -uo pipefail

MAPX="${MAPX:-/opt/mapx}"
SERVER_DIR="${SERVER_DIR:-$MAPX/steam}"
WORK="${WORK:-/tmp/criu-feasibility}"
SIZE="${SIZE:-1000}"
SEED="${SEED:-1337}"

rm -rf "$WORK"; mkdir -p "$WORK"

# --tcp-close: the server holds an established TCP connection to Steam, which CRIU refuses to dump
#   by default. Worldgen does not need it, so it is closed on restore rather than reconstructed.
# --file-locks: Unity holds locks on its bundle files.
DUMP_OPTS="--shell-job --leave-stopped --tcp-close --file-locks"
# --tcp-close is required on BOTH sides: restore refuses an image dumped with it unless told the
# same, since closing the connection changes what the restored process wakes up to.
RESTORE_OPTS="--shell-job --tcp-close"

pass() { echo "RESULT tier$1: PASS  ${2:-}"; }
fail() { echo "RESULT tier$1: FAIL  ${2:-}"; }

# Kill AND reap. A killed background job stays a zombie until its parent waits, and a zombie still
# owns its PID — so restore fails with "Can't fork for <pid>: File exists" because CRIU cannot
# recreate a process at a PID that is still occupied.
reap() {
    kill -9 "$1" 2>/dev/null || true
    wait "$1" 2>/dev/null || true
    for _ in $(seq 1 50); do
        kill -0 "$1" 2>/dev/null || break
        sleep 0.1
    done
}

command -v criu >/dev/null || { echo "criu not installed — run install-criu.sh first"; exit 1; }

# Dump, kill, restore, and confirm the restored process is still making progress.
# The counter file is the liveness proof: a restore that "succeeds" but leaves a wedged process is
# the failure mode that would otherwise look like a pass.
cycle() {
    local tier=$1 pid=$2 dir=$3 counter=$4
    mkdir -p "$dir"

    if ! criu dump -t "$pid" -D "$dir" $DUMP_OPTS -v4 -o dump.log; then
        fail "$tier" "dump failed — see $dir/dump.log"
        kill -9 "$pid" 2>/dev/null || true
        return 1
    fi
    echo "  image: $(du -sh "$dir" | cut -f1)"

    local before=0
    [ -n "$counter" ] && before=$(cat "$counter" 2>/dev/null || echo 0)
    reap "$pid"

    if ! criu restore -D "$dir" $RESTORE_OPTS -d -v4 -o restore.log; then
        fail "$tier" "restore failed — $(grep -m1 'Error' "$dir/restore.log" 2>/dev/null || echo "see $dir/restore.log")"
        return 1
    fi

    if [ -z "$counter" ]; then pass "$tier" "restored"; return 0; fi

    sleep 2
    local after; after=$(cat "$counter" 2>/dev/null || echo 0)
    if [ "$after" -gt "$before" ]; then pass "$tier" "restored and still running ($before -> $after)"
    else fail "$tier" "restored but made no progress ($before -> $after)"; fi
}

# ---------------------------------------------------------------- tier 1: trivial process
echo "== tier 1: trivial process =="
command -v python3 >/dev/null || { echo "python3 required for tiers 1-2"; exit 1; }

# Fork-free on purpose. A shell loop calling sleep(1) spawns a child every iteration, and restore
# then has to recreate a transient child PID that the kernel has since handed to someone else —
# "Can't fork for N: File exists". That is a property of the test, not of CRIU.
python3 -u -c "
import time
i = 0
while True:
    i += 1
    open('$WORK/t1.counter', 'w').write(str(i))
    time.sleep(0.2)
" &
T1=$!
sleep 1
cycle 1 "$T1" "$WORK/t1" "$WORK/t1.counter" || {
    echo "CRIU cannot checkpoint a single process here; tiers 2 and 3 are moot."
    pkill -f "$WORK/t1.counter" 2>/dev/null || true
    exit 1
}
pkill -f "$WORK/t1.counter" 2>/dev/null || true

# ---------------------------------------------------------------- tier 2: threaded runtime
echo
echo "== tier 2: multi-threaded runtime =="
MONO="$SERVER_DIR/RustDedicated_Data/MonoBleedingEdge/x86_64/mono"
if [ -x "$MONO" ] || command -v mono >/dev/null || command -v dotnet >/dev/null; then
    echo "  (managed runtime available — closest proxy to Unity's Mono short of tier 3)"
fi

# Threads plus a live mmap, which is what actually stresses restore. This is a weaker proxy than a
# real Mono process: no JIT pages, no Unity signal handlers. Only tier 3 settles those.
python3 -u -c "
import threading, time, mmap
buf = mmap.mmap(-1, 64 * 1024 * 1024)
def spin(n):
    x = 0
    while True:
        x = (x * 31 + n) & 0xffffffff
        buf[n * 8 % (len(buf) - 8)] = x & 0xff
        time.sleep(0.05)
for n in range(8):
    threading.Thread(target=spin, args=(n,), daemon=True).start()
i = 0
while True:
    i += 1
    open('$WORK/t2.counter', 'w').write(str(i))
    time.sleep(0.2)
" &
T2=$!
sleep 2
cycle 2 "$T2" "$WORK/t2" "$WORK/t2.counter" || true
pkill -f "$WORK/t2.counter" 2>/dev/null || true

# ---------------------------------------------------------------- tier 3: the real thing
echo
echo "== tier 3: RustDedicated parked at the barrier =="
EXE="$SERVER_DIR/RustDedicated"
if [ ! -x "$EXE" ]; then
    echo "SKIP tier3: no RustDedicated at $EXE (set SERVER_DIR)"
    exit 0
fi
if [ ! -f "$SERVER_DIR/HarmonyMods/MapExplorer.Rerun.dll" ]; then
    echo "SKIP tier3: MapExplorer.Rerun.dll not deployed to $SERVER_DIR/HarmonyMods"
    exit 0
fi

mkdir -p "$WORK/t3"
rm -rf "$SERVER_DIR/mapx-rerun"

export MAPX_BARRIER=1
export MAPX_BARRIER_FILE="$SERVER_DIR/mapx-rerun/seed"
unset MAPX_RERUN

cd "$SERVER_DIR"
./RustDedicated -batchmode -nographics -logfile "$WORK/t3/server.log" \
    +server.identity "criu-probe" +server.seed "$SEED" +server.worldsize "$SIZE" \
    +server.level "Procedural Map" +server.autouploadmap false +server.autouploadmapimages false &
T3=$!

echo "waiting for BARRIER READY (warmup is minutes, not seconds)..."
for _ in $(seq 1 180); do
    grep -q "BARRIER READY" "$SERVER_DIR/mapx-rerun/rerun.log" 2>/dev/null && break
    kill -0 "$T3" 2>/dev/null || { fail 3 "server exited during warmup — see $WORK/t3/server.log"; exit 1; }
    sleep 5
done

if ! grep -q "BARRIER READY" "$SERVER_DIR/mapx-rerun/rerun.log" 2>/dev/null; then
    fail 3 "barrier never reported ready — see $SERVER_DIR/mapx-rerun/rerun.log"
    kill -9 "$T3" 2>/dev/null || true
    exit 1
fi

echo "parked; checkpointing (this is the measurement that matters)"
/usr/bin/time -f "dump wall %e s" criu dump -t "$T3" -D "$WORK/t3" \
    $DUMP_OPTS -v4 -o dump.log 2>&1 | tail -5
grep -m3 -i 'error' "$WORK/t3/dump.log" 2>/dev/null || true

if [ ! -f "$WORK/t3/core-$T3.img" ] && [ ! -f "$WORK/t3/inventory.img" ]; then
    fail 3 "dump produced no images — see $WORK/t3/dump.log"
    kill -9 "$T3" 2>/dev/null || true
    exit 1
fi

echo "image size: $(du -sh "$WORK/t3" | cut -f1)"
reap "$T3"

echo "restoring"
if /usr/bin/time -f "restore wall %e s" criu restore -D "$WORK/t3" $RESTORE_OPTS -d -v4 -o restore.log 2>&1 | tail -5; then
    sleep 3
    echo "$SEED" > "$MAPX_BARRIER_FILE"
    for _ in $(seq 1 60); do
        grep -q "BARRIER RELEASED" "$SERVER_DIR/mapx-rerun/rerun.log" 2>/dev/null && break
        sleep 2
    done
    if grep -q "BARRIER RELEASED" "$SERVER_DIR/mapx-rerun/rerun.log" 2>/dev/null; then
        pass 3 "restored and resumed generation — snapshot/restore is viable"
    else
        fail 3 "restored but never resumed past the barrier — see $SERVER_DIR/mapx-rerun/rerun.log"
    fi
else
    fail 3 "restore failed — see $WORK/t3/restore.log"
fi

pkill -f RustDedicated 2>/dev/null || true
if tr -d '\0' < "$WORK/t3/server.log" 2>/dev/null | grep 'uploaded to backend'; then
    fail 3 "the server uploaded to Facepunch's backend despite +server.autouploadmap(images) false"
    exit 1
fi
echo
echo "logs under $WORK"
