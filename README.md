# rust-worldgen-rs

**A bit-exact Rust reimplementation of the procedural world generator in Facepunch's *Rust*.**
Give it a seed and a map size and it rebuilds the server's world one stage at a time: terrain,
erosion, rivers, roads, rails, monuments, dungeons and decor. Every stage is checked against state
captured from a live `RustDedicated` server.

> [!NOTE]
> The port targets a single server build at a time; which one, and whether its trace corpus exists
> yet, is in [TARGET-BUILD](docs/status/TARGET-BUILD.md). Facepunch changes worldgen roughly once a
> month, and each change is re-diffed and re-verified before a new build is supported. See
> [Keeping up with updates](#keeping-up-with-updates).

## Status

Last verified on build 27148878 (protocol 291), 2026-12-08; corpus and gaps in
[TARGET-BUILD](docs/status/TARGET-BUILD.md).

**Whole maps.** `generate` reads no capture of the world it builds, and the `.map` it writes is
compared record by record with the file the game wrote for the same seed and size. All ten
reference worlds are identical:

| Size | Seeds |
|---|---|
| 1000 | 12345, 6 |
| 2000 | 777 |
| 3000 | 31337 |
| 3500 | 2024 |
| 4500 | 1337, 4242, 98765, 555 |
| 6000 | 1337 |

The list is the rows of [`scripts/verify/mapcheck.sh`](scripts/verify/mapcheck.sh); `task mapcheck`
re-runs it. Most exposed a real divergence before they passed — see
[the 289 coverage note](claude_docs/research/2026-10-03-build-25675327-coverage.md) and
`claude_docs/research/2026-12-08-port-27148878/`.

**Stage by stage.** `task verify:all` scores each stage boundary against the captured rows with no
failing stage. `worldgen chain` replays the whole walk on its own output with no
drift at 1000 and 4500.

| Stage group | Status |
|---|---|
| Height, biome, topology and splat base layers | ✅ These stages call the game's own `RustNative.dll`. |
| Erosion and erosion splat | ✅ |
| Rivers, roads, rails and powerlines: layout, topology, terrain, texture, meshes | ✅ |
| Monument terrain and selection | ✅ |
| Dungeon grid and dungeon base | ✅ |
| Decor and cliff placers | ✅ A prefab carrying `PlaceCliffParameters` is refused; none of the reference worlds has one. |
| Procedural objects | ✅ |
| `.map` writer | ✅ Also round-trips the game's own `.map` files byte for byte |

**Limits.** One build only. `generate` still needs the game's `RustNative.dll` for the base
layers, the baked per-prefab libraries, and two trace-derived tables (the stage schedule and the
monument rules); [WORKER-PLAN](docs/deploy/WORKER-PLAN.md) tracks removing them. Sizes and seeds
outside the table above are unmeasured.

**Status key:** "bit-exact" means the port's output is identical, bit for bit, to the game's at
that boundary. A stage whose input and output are identical (because there was nothing for it to
change) does not count as proof. See
[COVERAGE.md § The four claims](docs/status/COVERAGE.md#the-four-claims-kept-apart).

**Speed:** a size-4500 map takes about 33 s end to end on 16 threads, of which erosion is about
16 s and writing the `.map` about 1 s. The game server spends roughly five minutes on the same
world; every game timing was taken with the capture probe attached, so that figure is an upper
bound. Measurements: [the 2026-10-03 perf pass](claude_docs/research/2026-10-03-perf/README.md)
and [PERF-EROSION](docs/perf/PERF-EROSION.md).

## How it's verified

1. **Capture.** [`probe/`](probe/) is a C# Harmony mod for `RustDedicated`. It snapshots every
   terrain layer at each worldgen stage boundary and records each stage's seed and order. This
   produces a *trace*.
2. **Replay.** `worldgen chain` runs every ported stage on the output of the stage before it, then
   scores each boundary against the trace. One divergence is enough to cause drift in every stage
   after it, so the first divergence is reported as the root cause.
3. **Control.** `task chain:control` poisons the starting state on purpose and confirms that the
   harness reports the failure. A scorer that never fails proves nothing.
4. **End to end.** `task mapcheck` generates whole `.map` files and compares them record by record
   with the files the game wrote.

Read [BIT-EXACT-METHOD](docs/guides/BIT-EXACT-METHOD.md) for the method and
[PORT-SPEC](docs/spec/PORT-SPEC.md) for the per-stage specification.

## Getting started

### Prerequisites

- A stable Rust toolchain.
- [go-task](https://taskfile.dev).
- PowerShell 7 (`pwsh`) and bash.
- An x86-64 machine. This is required because the base layers load `RustNative.dll`.
- A `RustDedicated` install of the [target build](docs/status/TARGET-BUILD.md), with its path in
  `RUST_SERVER_DIR` ([ENVIRONMENT](docs/guides/ENVIRONMENT.md) owns the variable,
  [QUICKSTART](docs/guides/QUICKSTART.md) the install steps). It supplies `RustNative.dll` and the
  asset bundles that the bakes are made from.
- A collection of traces with its path in `MAPX_TRACES`. Traces are captures, so they are not
  committed to this repo. You can capture your own with the probe; see
  [PROBE-RUNBOOK](docs/guides/PROBE-RUNBOOK.md).
- To build the probe: the .NET SDK (the probe targets `netstandard2.1`).
- To run `task bake`: a checkout of [rustmaps-viewer](https://github.com/Hexay/rustmaps-viewer).
  The bake crates read assets through its `rustmap-assets` crate. Their `Cargo.toml` files point at
  it with an absolute path, so you will need to edit that path for your machine.

### Build and test

```sh
task test          # unit tests for the bit-exact math; needs no fixtures
task test:all      # adds the trace-backed tests (needs MAPX_TRACES)
```

### Generate a world

```sh
task bake          # one-off: bake per-prefab data from the server install into bakes/<buildid>/ (slow)
task artefacts -- --build <buildid>  # one-off: schedule + rule tables from the traces into artefacts/<buildid>/
task doctor -- --size 4500           # preflight: install build, artefacts, bakes, AVX2
task map SIZE=4500 SEED=1337         # generate and open it in the viewer
```

`generate` reads no capture of the world it builds, and with the artefacts in place it reads no
trace at all. The stage schedule is fixed per build (the same at every size) and the rule tables per
build; both ship as `artefacts/<buildid>/`. `--out FILE.map` writes the result only if the world is
complete; `--partial` writes it anyway and names each gap. See [QUICKSTART](docs/guides/QUICKSTART.md).

### Replay against a capture

```sh
task chain -- --trace ../traces/<buildid>-1000-12345 --size 1000
task verify:all    # per-stage blame table across the whole corpus
task gate          # everything a change must pass: tests, clippy, golden, mapcheck, verify:all
```

Run `task --list` to see every task.

## Repository layout

```
worldgen/        the port: library, `worldgen` (generate, chain), `worldgen-lab` (investigation tools)
probe/           C# Harmony mod that captures per-stage state from a live server (the oracle)
tools/           bake crates (prefabbake, placementbake) that turn asset bundles into generate's inputs
scripts/         verify/ capture/ bake/ perf/ native/ decomp/ (most are wrapped by Taskfile.yml)
snapshots/       decompiled worldgen source for the target build, diffed on every update
docs/            spec/ guides/ status/ perf/ deploy/ history/
process-reuse/   experiments on reusing one server process across seeds
claude_docs/     working notes from AI-assisted sessions; not needed to build or run anything
```

[worldgen/README.md](worldgen/README.md) covers the crate itself: its stages, the CLI and the
`.map` format.

## Keeping up with updates

When the game updates, `task decomp:snapshot` decompiles the new server, `task decomp:diff` shows
what changed in worldgen, and `task decomp:rot` flags spec quotes that no longer match. After that,
set the new build in `port-build.env`, re-capture the corpus and re-baseline the gates — the full
checklist is [LOCKSTEP](docs/guides/LOCKSTEP.md).

## Documentation

| | |
|---|---|
| **Start here** | [PORT-SPEC](docs/spec/PORT-SPEC.md), then [PORTING-A-STAGE](docs/guides/PORTING-A-STAGE.md) |
| **Specs** | [STAGE-GRAPH](docs/spec/STAGE-GRAPH.md), [PLACEMENT-SPEC](docs/spec/PLACEMENT-SPEC.md), [GJK-SPEC](docs/spec/GJK-SPEC.md), [NATIVE-READING](docs/spec/NATIVE-READING.md) |
| **Method** | [BIT-EXACT-METHOD](docs/guides/BIT-EXACT-METHOD.md), [DECOMP-DIFF](docs/guides/DECOMP-DIFF.md) |
| **Running** | [QUICKSTART](docs/guides/QUICKSTART.md) (zero to a map in the viewer), [ENVIRONMENT](docs/guides/ENVIRONMENT.md), [SEED-SEARCH](docs/guides/SEED-SEARCH.md), [CUSTOM-GENERATOR](docs/guides/CUSTOM-GENERATOR.md), [CUSTOM-POSTPROCESS](docs/guides/CUSTOM-POSTPROCESS.md) |
| **Captures** | [PROBE-RUNBOOK](docs/guides/PROBE-RUNBOOK.md), [CUSTOM-CAPTURES](docs/guides/CUSTOM-CAPTURES.md), [PLACEMENT-BAKE](docs/guides/PLACEMENT-BAKE.md) |
| **Status** | [TARGET-BUILD](docs/status/TARGET-BUILD.md) (target build and corpus state), [COVERAGE](docs/status/COVERAGE.md) (what "bit-exact" claims) |
| **Performance** | [PERF-CHAIN](docs/perf/PERF-CHAIN.md), [PERF-EROSION](docs/perf/PERF-EROSION.md), [PERF-PLACERS](docs/perf/PERF-PLACERS.md) |
| **Deployment** | [WORKER-PLAN](docs/deploy/WORKER-PLAN.md), [WORKER-HARDWARE](docs/deploy/WORKER-HARDWARE.md), [LINUX-WORKER](docs/deploy/LINUX-WORKER.md), [NATIVE-PORT-SCOPE](docs/deploy/NATIVE-PORT-SCOPE.md) |

Finished or superseded plans are kept in [docs/history/](docs/history/) to show where decisions
came from.

## Legal

This project is not affiliated with or endorsed by Facepunch Studios. *Rust* is a trademark of
Facepunch Studios Ltd.

The repo contains no game binaries, asset bundles or captures. You need your own `RustDedicated`
install to run anything that touches game data. The files under `snapshots/` are decompiled from
the server and remain Facepunch's code. They are kept for reference and diffing only, and the
license below does not cover them.

## License

MIT — see [LICENSE](LICENSE). It does not cover `snapshots/` or any game data.
