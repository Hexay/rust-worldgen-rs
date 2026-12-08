#!/usr/bin/env bash
# Bakes every per-prefab library `worldgen generate` needs from the installed server's bundles, into
# bakes/<buildid>/. Keyed on the build because the bundles are: a 288 bake under a 287 schedule is a
# vintage cross, and the directory name is what makes one visible.
#
#   scripts/bake/bake.sh [server-dir]
set -eu

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/scripts/paths.sh"
SERVER=${1:-$RUST_SERVER_DIR}
# The manifest, not steamcmd's exit code — see the repo CLAUDE.md. A +force_install_dir install keeps it
# in <server>/steamapps.
ACF=$SERVER/steamapps/appmanifest_258550.acf
[ -f "$ACF" ] || ACF=$SERVER/../../appmanifest_258550.acf
BUILD=$(grep -o '"buildid"[[:space:]]*"[0-9]*"' "$ACF" | grep -o '[0-9][0-9]*')
# An empty key would bake into bakes/ itself, and the vintage is the one thing the key is for.
[ -n "$BUILD" ] || { echo "no buildid in $ACF"; exit 2; }
OUT=$ROOT/bakes/$BUILD
SHARED=$SERVER/Bundles/shared
mkdir -p "$OUT/cache"

cargo build --release -q --manifest-path "$ROOT/tools/prefabbake/Cargo.toml"
BAKE=$ROOT/tools/prefabbake/target/release/prefabbake.exe

# One pass over assetscenes serves every library it holds. --builtin: every WaterBody collider is
# Unity's built-in cylinder, which lives there and not in a bundle.
"$BAKE" "$SHARED/assetscenes.bundle" --cache "$OUT/cache" --content "$SHARED/content.bundle" \
  --builtin "$SERVER/RustDedicated_Data/Resources/unity default resources" \
  --write "$OUT/env_volumes.json" \
  --write-heights "$OUT/height_maps.json" \
  --write-dungeon "$OUT/dungeon_parts.json" \
  --write-connects "$OUT/path_connects.json" \
  --write-base "$OUT/dungeon_base.json" \
  --write-footprints "$OUT/footprints.json"
# Convex colliders (the WaterBody cylinders) raycast PhysX's cooked hull, which only PhysX's own
# cooking produces — `worldgen-lab cook-convex`, built against a PhysX 4.1 checkout in its own target dir.
: "${PHYSX_SRC:?set PHYSX_SRC to a checkout of NVIDIAGameWorks/PhysX branch 4.1}"
cargo build --release -q --features physx --target-dir "$ROOT/worldgen/target/physx" \
  --manifest-path "$ROOT/worldgen/Cargo.toml"
"$ROOT/worldgen/target/physx/release/worldgen-lab.exe" cook-convex --input "$OUT/height_maps.json"
# The mesh stages' template meshes live in the map scene, not the asset scenes.
"$BAKE" "$SERVER/Bundles/maps/maps.bundle" --cache "$OUT/cache" --content "$SHARED/content.bundle" \
  --write-pathmesh "$OUT/path_meshes.json"

# Monument TerrainPlacement textures — docs/guides/PLACEMENT-BAKE.md "Running it". Without MAPX_PLACEMENTS the
# port keys this on a %TEMP% path, which a temp sweep deletes, and every monument stage then blocks.
# The sibling of the main checkout, not of $ROOT: a worktree sits three directories deeper.
VIEWER=$(dirname "$(git -C "$ROOT" rev-parse --path-format=absolute --git-common-dir)")/../viewer
cargo build --release -q --manifest-path "$VIEWER/Cargo.toml" -p rustmap-assets --bin manifest
"$VIEWER/target/release/manifest.exe" "$SHARED/content.bundle" \
  --guids "$OUT/cache/guids.tsv" --pool "$OUT/cache/pool.tsv"
cargo build --release -q --manifest-path "$ROOT/tools/placementbake/Cargo.toml"
"$ROOT/tools/placementbake/target/release/placementbake.exe" "$SHARED/monuments.bundle" \
  "$OUT/cache/guids.tsv" --write "$OUT/placements.bin"
cargo build --release -q --manifest-path "$ROOT/worldgen/Cargo.toml"
"$ROOT/worldgen/target/release/worldgen-lab.exe" placements --input "$OUT/placements.bin" | tail -3

echo "baked build $BUILD into $OUT"
