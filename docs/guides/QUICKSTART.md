# Quickstart: from zero to a map

`task map SIZE=4500 SEED=1337` generates a world with the port and opens it in the viewer. This page
is everything that has to be on disk first, and why.

## What you need

| piece | where it comes from | ships with the repo? |
|---|---|---|
| x86-64 machine, AVX2 preferred | — | — (without AVX2 erosion falls back to scalar kernels: same bits, slower) |
| Rust toolchain, [go-task](https://taskfile.dev), bash, Python 3, Node | your package manager | — |
| `RustDedicated` of a **supported build**, path in `RUST_SERVER_DIR` | steamcmd, app 258550 | no — supplies `RustNative.dll` and the bundles the bakes read |
| bakes, `bakes/<build>/` | `task bake` against that install | no — derived from game bundles on your machine |
| artefacts, `artefacts/<build>/` | `task artefacts` from traces, or an artefact release | no — schedule and rule tables, probe output only |
| the viewer, `../viewer/web` | the rustmaps-viewer checkout beside this repo | separate repo |

A supported build is one with an `artefacts/<build>/` directory; which build the port targets is in
[TARGET-BUILD](../status/TARGET-BUILD.md). `worldgen doctor` lists the artefacts on disk when the
install does not match.

## Steps

```sh
# 1. The server. +force_install_dir keeps its appmanifest in <dir>/steamapps, where doctor reads the build.
#    Without -beta steamcmd installs `public`; confirm "buildid" in the appmanifest afterwards.
steamcmd +force_install_dir C:/rust-builds/<build> +login anonymous +app_update 258550 validate +quit
export RUST_SERVER_DIR=C:/rust-builds/<build>     # see ENVIRONMENT for the default

# 2. Bakes — slow; needs PHYSX_SRC (a PhysX 4.1 checkout) and the viewer checkout. See PLACEMENT-BAKE.
task bake

# 3. Artefacts — from this build's traces (MAPX_TRACES), or unpack a release into artefacts/<build>/.
task artefacts -- --build <build>

# 4. Preflight. Exit code = number of MISSING lines; each names the command that supplies it.
task doctor -- --size 4500

# 5. Generate and view. Writes maps/4500-1337.map, serves maps/ on :8765 with CORS, starts vite on
#    :5173 if nothing answers there, and opens http://localhost:5173/?map=http://localhost:8765/4500-1337.map
task map SIZE=4500 SEED=1337
```

From the repo root the same task is `task map SIZE=… SEED=…` (the root Taskfile delegates).
`OUT`, `MAP_PORT` and `MAPX_VIEWER` move the output directory, the port and the viewer checkout.

Without the viewer: `worldgen generate --seed 1337 --size 4500 --partial --out 4500-1337.map`.
With no `--schedule`, `generate` resolves everything as `doctor` prints it and refuses before the
first stage if anything is missing. `--partial` is needed on every world: the order-1
`ProcessProceduralObjects` row reports NEEDS (it has nothing to raise yet), which blocks a strict emit.

## Artefacts

`scripts/bake/artefacts.py` writes, per build:

```
artefacts/<build>/
  manifest.json     build, procgen, pins, sizes the schedule was checked at, sha256 of every file
  schedule/         stages.jsonl (stage records: class, declaredOn, seedIn, fields, order) + world.json (vintage only)
  rules/<capture>/  monuments.json / assetrules.json / decor.json / dungeonrules.json, as found
                    in the captures of this build, + a vintage-only world.json
```

Both halves are shaped like the traces they replace, so `generate` reaches them through the
lookups it already uses for traces and nothing in the library changed:

- `schedule/` is a schedule trace: `--schedule` points at it.
- `rules/` is the trace collection with only its **asset-state** dumps left, under the original
  capture names and mtimes. Monument rules, `pathConnects`, `decor.json` and `dungeonrules.json` are
  found by sibling searches (name order, same build first, newest first, first-wins merges), and a
  mirror makes every search walk the same candidates in the same order, which makes byte-identity
  structural rather than something only tested. A single merged directory was tried first and lost
  the roadside-monument rules that only `-4500-1337-rules` carries.
- The pins (`MAPX_RULES_TRACE`, `MAPX_ASSET_RULES`) are recorded in `manifest.json` as the
  captures `scripts/verify/mapcheck.sh` pins, and `generate` applies them.
- Run state (`dungeon.json`, `prefabs.json`, `env_volumes.json`, `placement-matrices.json`) is never
  copied, so a run can never borrow a captured world. The work directory `generate` writes
  (`mapx-generate-SIZE-SEED/world.json`) lands in `rules/`, as it lands beside a rules trace.
- Byte-identical copies collapse to the newest (`dungeonrules.json`: 4 copies, 1 kept). At
  25675327 the directory is ~150 MB, mostly the two rules captures' `monuments.json` and
  `assetrules.json`. Shrinking it is `assetrulesbake` (WORKER-PLAN §3 route B).

## Sizes

**The schedule is a function of the build, not of the size.** At 25675327, every world capture
(1000, 2000, 3000, 3500, 4500 x4 seeds, 6000) has the identical stage sequence: class,
`declaredOn`, seed offset and every serialised field. Only the last five `order` numbers differ,
because `order` is a running record counter. The source agrees: `ProceduralComponent.ShouldRun`
reads `Disabled`, `World.Cached` and `Mode`, and never the size. Size-dependent behaviour
(`MinWorldSize`, `TargetCountWorldSizeMultiplier`) lives inside `Process`, which the port implements
per stage. So one schedule per build covers every size, including sizes nobody captured.

Validation: the artefact schedule is extracted from 1000/12345 alone, and generating the eight other
reference worlds from it reproduces each game `.map` record for record. Sizes 2000, 3000, 3500,
4500 and 6000 are held out (`task mapcheck:artefacts`).

What is not covered:

- An uncaptured size (3750, say) runs the game's sequence, but no reference `.map` scores it.
  `doctor --size` reports it as WARN, not as an error. Scoring one takes a capture at that size:
  `task probe:run -- -Seed S -Size N -Verify`, its `.map` copied into `traces/mapcheck-refs/`, and a
  `mapcheck.sh` row.
- Sizes outside 1000–6000 are outside every capture and outside the monument curves' keys. They are
  reported as WARN.
- A new build can break size-independence. `task artefacts` re-checks it on every extraction and
  refuses, naming the disagreeing captures, if two world captures of the build differ.

## Checking it

```sh
task mapcheck:artefacts                         # every reference row generated from artefacts/<build> alone
ONLY="4500/4242" ARTEFACTS=1 OUT=/tmp/mc bash scripts/verify/mapcheck.sh   # one row, private output dir
task golden                                     # the trace-mode path is unchanged
```
