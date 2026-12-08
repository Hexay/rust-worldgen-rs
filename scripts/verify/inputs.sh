#!/usr/bin/env bash
# Source, don't run: what every end-to-end gate needs before its first row. A missing corpus or bake
# exits 2 with one line, instead of every row failing on its own.
#
#   PROFILE=fast scripts/verify/<gate>.sh   # binaries from worldgen/target/<PROFILE>; default release
#
# Sets PORT_BUILD (port-build.env), MAPX_TRACES and the bakes (bake-env.sh), T, BIN and LAB.
_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$_root/scripts/bake/bake-env.sh" || exit 2
T=$MAPX_TRACES
PROFILE=${PROFILE:-release}
BIN=${BIN:-$_root/worldgen/target/$PROFILE/worldgen.exe}
LAB=${LAB:-$_root/worldgen/target/$PROFILE/worldgen-lab.exe}

# Rules every generate row reads. Decor rules: <build>-1000-12345. Monument rules (MAPX_RULES_TRACE):
# <build>-6000-1337-rules, the one mapcheck world spawning both train_tunnel_double_entrance variants,
# whose monumentInfo PlaceMonumentsRoadside reads. Asset rules: per size (assets_for).
RULES=$PORT_BUILD-1000-12345 MONUMENT_RULES=$PORT_BUILD-6000-1337-rules ASSETS=$PORT_BUILD-4500-1337-assetrules

# assets_for SIZE — <build>-SIZE-*-assetrules when captured (MinWorldSize prefabs such as mountain_1
# at 5000 only load at that size), else $ASSETS.
assets_for() {
  local dir
  for dir in "$T/$PORT_BUILD-$1-"*-assetrules; do
    [ -f "$dir/assetrules.json" ] && { echo "${dir##*/}"; return; }
  done
  echo "$ASSETS"
}

# need_traces NAME... — each must exist under $T.
need_traces() {
  [ -d "$T" ] || { echo "no trace corpus at $T — capture build $PORT_BUILD first (docs/guides/PROBE-RUNBOOK.md)" >&2; exit 2; }
  local name missing=()
  for name in "$@"; do [ -e "$T/$name" ] || missing+=("$name"); done
  [ ${#missing[@]} -eq 0 ] || { echo "missing from $T: ${missing[*]}" >&2; exit 2; }
}
