#!/usr/bin/env bash
# Source, don't run: wires every baked library into the environment for `worldgen`.
#
#   . scripts/bake/bake-env.sh            # BAKE overrides the directory (default: the newest under bakes/)
#
# Shared by generate.sh and verify-all.sh, so a stage that needs a bake finds it the same way in
# both — a verify run without these reports bake ERRORs that read like port failures.
_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
# bakes/ and traces/ are ignored, so a worktree has neither: both resolve to the main tree's.
MAIN_TREE=$(dirname "$(git -C "$_root" rev-parse --path-format=absolute --git-common-dir)")
export MAPX_TRACES=${MAPX_TRACES:-$MAIN_TREE/traces}
BAKE=${BAKE:-$(ls -d "$MAIN_TREE"/bakes/*/ 2>/dev/null | sort | tail -1)}
BAKE=${BAKE%/}
[ -d "$BAKE" ] || { echo "no bake under $MAIN_TREE/bakes — run scripts/bake/bake.sh"; return 2 2>/dev/null || exit 2; }

# A pre-set variable wins, so one artefact can be trialled without touching the bake.
export MAPX_ENV_VOLUMES=${MAPX_ENV_VOLUMES:-$BAKE/env_volumes.json}
export MAPX_HEIGHT_MAPS=${MAPX_HEIGHT_MAPS:-$BAKE/height_maps.json}
export MAPX_DUNGEON_PARTS=${MAPX_DUNGEON_PARTS:-$BAKE/dungeon_parts.json}
export MAPX_PATH_CONNECTS=${MAPX_PATH_CONNECTS:-$BAKE/path_connects.json}
export MAPX_DUNGEON_BASE=${MAPX_DUNGEON_BASE:-$BAKE/dungeon_base.json}
export MAPX_FOOTPRINTS=${MAPX_FOOTPRINTS:-$BAKE/footprints.json}
export MAPX_PATH_MESHES=${MAPX_PATH_MESHES:-$BAKE/path_meshes.json}
export MAPX_PLACEMENTS=${MAPX_PLACEMENTS:-$BAKE/placements.bin}
