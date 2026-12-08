# Target build

The one place the docs state which build the port targets and what state its corpus is in. Every
other doc points here instead of naming a build. The machine-readable pin is `port-build.env` at
the repo root; scripts and `worldgen` read that, and this page must agree with it.

Last updated **2026-12-08**.

| | |
|---|---|
| Pinned (`port-build.env`) | **27148878** (`public`, the December 2026 wipe), protocol 291, server dir `C:/rust-builds/public-27148878` |
| Next target | none. Watch `staging` as an early warning only ([LOCKSTEP](../guides/LOCKSTEP.md)) |
| Bakes / artefacts | `bakes/27148878` (chained `path_connects.json`); `artefacts/27148878` (rules pin `6000-1337-rules`; `ARTEFACTS=1` mapcheck 10/10 BIT-EXACT) |
| End-to-end refs | `traces/mapcheck-refs/27148878-*.map` (10 rows), `traces/golden` |

## Trace corpus (`traces/`, all 27148878)

| trace | role |
|---|---|
| `1000-12345` | `-Full -PlacementMatrix '*'`: chain, verify:all, decor rules (`RULES`) |
| `4500-1337` | `-AllStages`: chain, verify:all, mapcheck schedule |
| `4500-1337-matrix` | scoped uncapped `placement-matrices.json` (the `-AllStages` one is capped) |
| `6000-1337-rules` | monument rules (`MAPX_RULES_TRACE`): the one mapcheck world spawning both tunnel entrance variants |
| `{1000-12345,4500-1337,6000-1337}-assetrules` | asset rules per size (`assets_for` in `scripts/verify/inputs.sh`) |
| `1000-6`, `2000-777`, `3000-31337`, `3500-2024`, `4500-{4242,98765,555}`, `6000-1337` | mapcheck schedules |
| `3000-31337-all` | `-AllStages` at 3000: verify:all |
| `{1000-12345,3000-31337}-erosion` | default profile (`erosion/iterations.txt`): erosion corpus test, verify:all |
| `2000-777-dungeon` | `-DungeonGrid`: verify:all, dungeon_base bake test |
| `gjk-witness` | `-GjkInput` (`worldgen-lab gjk --out`): verify:all `OBB.SqrDistance` |
| `1000-12345-{map,procobj,rules}`, `6000-1337-harbors`, `raycast-oracle` | diagnostics |

## Last verified

**27148878 (protocol 291)**, 2026-12-08: `task gate` (`PROFILE=fast`) green — tests 0 failed 0
ignored, mapcheck 10/10 BIT-EXACT, verify:all 6/6 rows 0 failed; `task chain` 0 failed and 0
patched at 1000 and 4500. Write-ups:
`claude_docs/research/2026-12-08-port-27148878/`.

## Retargeting

Follow [LOCKSTEP](../guides/LOCKSTEP.md); update this page and `port-build.env` together.
