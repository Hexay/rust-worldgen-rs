#!/usr/bin/env bash
# Every merge gate, one at a time, with one verdict line each and one exit code.
#
#   scripts/verify/gate.sh                 # from the tree under test; a worktree uses the main tree's traces/bakes
#
# Steps: tests with the corpus on, clippy with warnings denied, release build, golden, mapcheck,
# verify-all. Sequential on purpose — a 4500 generate beside the test suite runs this machine out
# of memory. Logs stay in the directory printed at the end; exit is non-zero when any step failed.
set -u
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/bake/bake-env.sh" || exit 2
MANIFEST=$ROOT/worldgen/Cargo.toml
LOGS=$(mktemp -d)

verdicts=()
fail=0
step() {
  local name=$1; shift
  "$@" > "$LOGS/$name.log" 2>&1
  local status=$?
  if [ $status -eq 0 ]; then verdicts+=("$(printf '%-11s ok' "$name")"); else verdicts+=("$(printf '%-11s FAILED (exit %s — %s)' "$name" "$status" "$LOGS/$name.log")"); fail=1; fi
  return $status
}

echo "gate: $(git -C "$ROOT" log --oneline -1)"
# MAPX_TRACES and the bakes are read at build time, so their tests are compiled in; an ignored test is a failure here.
# --include-ignored would also run the tests of a capture the corpus does not hold, so those are skipped by module.
skips=()
[ -n "${MAPX_PROCOBJ_REPLAY:-}" ] || skips+=(--skip proc_objects::replay::tests)
[ -n "${MAPX_PROCOBJ_WATER_CAPTURE:-}" ] && [ -n "${MAPX_PROCOBJ_REPLAY:-}" ] || skips+=(--skip proc_objects::water::capture_tests)
step test cargo test --profile fast --manifest-path "$MANIFEST" -- --include-ignored "${skips[@]}"
tests=$(grep -E '^test result:' "$LOGS/test.log" | awk '{p+=$4; f+=$6; i+=$8} END {print p+0 " passed, " f+0 " failed, " i+0 " ignored"}')
case $tests in *" 0 failed, 0 ignored") ;; *) verdicts+=("$(printf '%-11s FAILED (%s)' tests "$tests")"); fail=1 ;; esac
step clippy cargo clippy --profile fast -q --manifest-path "$MANIFEST" --all-targets -- -D warnings
if step build cargo build --release -q --manifest-path "$MANIFEST"; then
  step golden bash "$ROOT/scripts/verify/golden.sh" check
  step mapcheck bash "$ROOT/scripts/verify/mapcheck.sh"
  step verify-all bash "$ROOT/scripts/verify/verify-all.sh"
else
  verdicts+=("golden, mapcheck, verify-all  SKIPPED (no release binary)")
fi

echo
echo "===== GATE  ($tests)"
printf '%s\n' "${verdicts[@]}"
[ -f "$LOGS/mapcheck.log" ] && sed -n '/===== MAPCHECK/,$p' "$LOGS/mapcheck.log" | sed 1d
[ -f "$LOGS/verify-all.log" ] && sed -n '/===== TALLY/,$p' "$LOGS/verify-all.log" | sed 1d
echo "logs: $LOGS"
exit $fail
