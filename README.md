<div align="center">

# rust-worldgen-rs

**A bit-exact Rust reimplementation of the procedural world generator in Facepunch's *Rust*.**

[![ci](https://github.com/Hexay/rust-worldgen-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Hexay/rust-worldgen-rs/actions/workflows/ci.yml)
[![license: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<img src="docs/media/generation.gif" width="640" alt="A size-3000 world built stage by stage: height map, biomes, splat textures, erosion, rivers, monuments, roads and rails, final map">

<sub>Seed 31337, size 3000, rendered from <code>generate</code>'s own stage outputs (<code>task media:gif</code>).</sub>

</div>

Give it a seed and a map size and it rebuilds the server's world one stage at a time — terrain,
erosion, rivers, roads, rails, monuments, dungeons and decor — then writes the same `.map` file the
game would. Every stage is checked against state captured from a live `RustDedicated` server.

## Highlights

- **Identical output.** Whole `.map` files match the game's record for record on every reference
  world, and each stage boundary matches the captured game state bit for bit.
- **No game process.** `generate` needs no Unity and no running server, and reads no capture of the
  world it builds.
- **Fast.** A size-4500 world takes about 33 s end to end on 16 threads; the game server spends
  roughly five minutes, an upper bound since it was timed with the probe attached
  ([PERF-CHAIN](docs/perf/PERF-CHAIN.md), [PERF-EROSION](docs/perf/PERF-EROSION.md)).
- **Verified, not assumed.** Float behaviour that is invisible in the decompiled source (Burst's
  math library, Mono's double-precision evaluation, flushed denormals) is measured against the game
  and pinned down per stage.

## Status

Targets one server build at a time: **27148878** (protocol 291), last verified 2026-12-08. The pin,
corpus and known gaps are in [TARGET-BUILD](docs/status/TARGET-BUILD.md).

**Whole maps.** `generate` output is compared record by record with the `.map` the game wrote for
the same seed and size. All ten reference worlds are identical:

| Size | Seeds |
|---|---|
| 1000 | 12345, 6 |
| 2000 | 777 |
| 3000 | 31337 |
| 3500 | 2024 |
| 4500 | 1337, 4242, 98765, 555 |
| 6000 | 1337 |

The list is the rows of [`scripts/verify/mapcheck.sh`](scripts/verify/mapcheck.sh); `task mapcheck`
re-runs it. Sizes and seeds outside the table are unmeasured.

**Stage by stage.** `task verify:all` scores every stage boundary against the captured state with no
failing stage, and `worldgen chain` replays the whole walk on its own output with no drift at 1000
and 4500.

| Stage group | Status |
|---|---|
| Height, biome, topology and splat base layers | ✅ via the game's own `RustNative.dll` |
| Erosion and erosion splat | ✅ |
| Rivers, roads, rails and powerlines (layout, topology, terrain, texture, meshes) | ✅ |
| Monument terrain and selection | ✅ |
| Dungeon grid and dungeon base | ✅ |
| Decor and cliff placers | ✅ ¹ |
| Procedural objects | ✅ |
| `.map` writer | ✅ also round-trips the game's own `.map` files byte for byte |

¹ A prefab carrying `PlaceCliffParameters` is refused; none of the reference worlds has one.

"Bit-exact" means identical, bit for bit, to the game at that boundary. A stage whose input and
output are identical does not count as proof — see
[COVERAGE § The four claims](docs/status/COVERAGE.md#the-four-claims-kept-apart).

**Limits.** One build at a time. `generate` still loads `RustNative.dll` for the four base layers,
and reads the baked per-prefab libraries plus two per-build tables (stage schedule and monument
rules); [WORKER-PLAN](docs/deploy/WORKER-PLAN.md) tracks removing them. Facepunch changes worldgen
roughly monthly, and each update is re-diffed and re-verified before it is supported.

## How verification works

1. **Capture.** [`probe/`](probe/) is a C# Harmony mod for `RustDedicated` that snapshots every
   terrain layer at each worldgen stage boundary, with each stage's seed and order — a *trace*.
2. **Replay.** `worldgen chain` runs every ported stage on the previous stage's output and scores
   each boundary against the trace. The first divergence is reported as the root cause, since it
   drifts everything after it.
3. **Control.** `task chain:control` poisons the starting state on purpose and confirms the harness
   fails. A scorer that never fails proves nothing.
4. **End to end.** `task mapcheck` generates whole `.map` files and compares them record by record
   with the game's.

Method: [BIT-EXACT-METHOD](docs/guides/BIT-EXACT-METHOD.md). Per-stage specification:
[PORT-SPEC](docs/spec/PORT-SPEC.md).

## Quickstart

**Requirements:** stable Rust, [go-task](https://taskfile.dev), PowerShell 7 and bash, an x86-64
machine (the base layers load `RustNative.dll`), and a `RustDedicated` install of the target build
with its path in `RUST_SERVER_DIR`. Trace-backed tests also need a capture corpus in `MAPX_TRACES`;
traces are not committed, but the probe makes them ([PROBE-RUNBOOK](docs/guides/PROBE-RUNBOOK.md)).
Building the probe needs the .NET SDK; `task bake` needs a checkout of
[rustmaps-viewer](https://github.com/Hexay/rustmaps-viewer), whose `rustmap-assets` crate the bake
crates reference by an absolute path you will need to edit.
[ENVIRONMENT](docs/guides/ENVIRONMENT.md) lists every variable.

```sh
task test                            # unit tests for the bit-exact math; no fixtures
task test:all                        # adds the trace-backed tests (needs MAPX_TRACES)

task bake                            # one-off: per-prefab data from the server install -> bakes/<buildid>/
task artefacts -- --build <buildid>  # one-off: schedule + rule tables from traces -> artefacts/<buildid>/
task doctor -- --size 4500           # preflight: install build, artefacts, bakes, AVX2
task map SIZE=4500 SEED=1337         # generate a world and open it in the viewer

task chain -- --trace ../traces/<buildid>-1000-12345 --size 1000   # replay against a capture
task gate                            # everything a change must pass
```

`--out FILE.map` writes a world only if it is complete; `--partial` writes it anyway and names each
gap. [QUICKSTART](docs/guides/QUICKSTART.md) goes from zero to a map in the viewer; `task --list`
shows every task.

## Repository layout

```
worldgen/        the port: library, `worldgen` (generate, chain), `worldgen-lab` (investigation tools)
probe/           C# Harmony mod that captures per-stage state from a live server (the oracle)
tools/           bake crates (prefabbake, placementbake) that turn asset bundles into generate's inputs
scripts/         verify/ capture/ bake/ perf/ native/ decomp/ media/, mostly wrapped by Taskfile.yml
docs/            spec/ guides/ status/ perf/ deploy/ history/
process-reuse/   experiments on reusing one server process across seeds
```

[worldgen/README.md](worldgen/README.md) covers the crate: its stages, the CLI and the `.map` format.

## Keeping up with game updates

`task decomp:snapshot` decompiles the new server into a local `snapshots/` directory,
`task decomp:diff` shows what changed in worldgen, and `task decomp:rot` flags spec quotes that no
longer match. Then retarget `port-build.env`, re-capture the corpus and re-baseline the gates —
the checklist is [LOCKSTEP](docs/guides/LOCKSTEP.md).

## Documentation

| | |
|---|---|
| **Start here** | [PORT-SPEC](docs/spec/PORT-SPEC.md), then [PORTING-A-STAGE](docs/guides/PORTING-A-STAGE.md) |
| **Specs** | [STAGE-GRAPH](docs/spec/STAGE-GRAPH.md), [PLACEMENT-SPEC](docs/spec/PLACEMENT-SPEC.md), [GJK-SPEC](docs/spec/GJK-SPEC.md), [NATIVE-READING](docs/spec/NATIVE-READING.md) |
| **Method** | [BIT-EXACT-METHOD](docs/guides/BIT-EXACT-METHOD.md), [DECOMP-DIFF](docs/guides/DECOMP-DIFF.md) |
| **Running** | [QUICKSTART](docs/guides/QUICKSTART.md), [ENVIRONMENT](docs/guides/ENVIRONMENT.md), [SEED-SEARCH](docs/guides/SEED-SEARCH.md), [CUSTOM-GENERATOR](docs/guides/CUSTOM-GENERATOR.md), [CUSTOM-POSTPROCESS](docs/guides/CUSTOM-POSTPROCESS.md), [RUSTMAPGEN](docs/guides/RUSTMAPGEN.md) |
| **Captures** | [PROBE-RUNBOOK](docs/guides/PROBE-RUNBOOK.md), [CUSTOM-CAPTURES](docs/guides/CUSTOM-CAPTURES.md), [PLACEMENT-BAKE](docs/guides/PLACEMENT-BAKE.md) |
| **Status** | [TARGET-BUILD](docs/status/TARGET-BUILD.md), [COVERAGE](docs/status/COVERAGE.md) |
| **Performance** | [PERF-CHAIN](docs/perf/PERF-CHAIN.md), [PERF-EROSION](docs/perf/PERF-EROSION.md), [PERF-PLACERS](docs/perf/PERF-PLACERS.md) |
| **Deployment** | [WORKER-PLAN](docs/deploy/WORKER-PLAN.md), [WORKER-HARDWARE](docs/deploy/WORKER-HARDWARE.md), [LINUX-WORKER](docs/deploy/LINUX-WORKER.md), [NATIVE-PORT-SCOPE](docs/deploy/NATIVE-PORT-SCOPE.md) |

Finished or superseded plans live in [docs/history/](docs/history/).

## Legal

Not affiliated with or endorsed by Facepunch Studios. *Rust* is a trademark of Facepunch Studios Ltd.

This repository contains no game binaries, asset bundles, captures or decompiled game code. You need
your own `RustDedicated` install to run anything that touches game data. Decompiled server source,
used only to diff game updates, is kept locally and not published.

## License

MIT — see [LICENSE](LICENSE). It does not cover any game data or game code.
