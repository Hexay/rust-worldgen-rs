# rust-worldgen-rs

**A bit-exact Rust reimplementation of the procedural world generator in Facepunch's *Rust*.**
Give it a seed and a map size and it rebuilds the server's world one stage at a time: terrain,
erosion, rivers, roads, rails, monuments, dungeons and decor. Every stage is checked against state
captured from a live `RustDedicated` server.

> [!NOTE]
> The port targets a single server build, **25675327 (protocol 289)**. Facepunch changes worldgen
> roughly once a month, and each change is re-diffed and re-verified before a new build is
> supported. See [Keeping up with updates](#keeping-up-with-updates).

## Status

On build 25675327, measured 2026-10-04:

**Correctness.** `generate` reads no capture of the world it builds, and the `.map` it writes is
identical, record by record, to the file the game wrote for the same seed and size. That holds for
all nine reference worlds, from size 1000 to 6000, listed in
[`scripts/verify/mapcheck.sh`](scripts/verify/mapcheck.sh); `task mapcheck` re-runs them.

**Performance.** One size-4500 map on a Ryzen 7800X3D (16 threads, dual-channel DDR5-4800):

| | Wall time | Peak memory |
|---|---|---|
| Game server | about 5 min | 6.6 GB |
| This port | 33 s | 1 GB |
| Gain | 9× faster | 6.6× less |

The game's time was taken with the capture probe attached, so it is an upper bound and so is the
9×. Its memory figure covers the whole server process, of which about 2.2 GB is Unity and asset
overhead that does not depend on map size.

**Limits.** One build only. `generate` still needs the game's `RustNative.dll` for the base
layers, the baked per-prefab libraries, and two trace-derived tables (the stage schedule and the
monument rules); [WORKER-PLAN](docs/deploy/WORKER-PLAN.md) tracks removing them. Sizes and seeds
outside the reference worlds are unmeasured.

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
- A `RustDedicated` install of the build the port targets, with its path in `RUST_SERVER_DIR`. The
  install supplies `RustNative.dll` and the asset bundles that the bakes are made from.
- A collection of traces with its path in `MAPX_TRACES`. Traces are captures, so they are not
  committed to this repo. You can capture your own with the probe; see
  [PROBE-RUNBOOK](docs/guides/PROBE-RUNBOOK.md).
- To build the probe: the .NET SDK (the probe targets `netstandard2.1`).

### Build and test

```sh
task test          # unit tests for the bit-exact math; needs no fixtures
task test:all      # adds the trace-backed tests (needs MAPX_TRACES)
```

### Generate a world

```sh
task bake          # one-off: bake per-prefab data from the server install into bakes/<buildid>/ (slow)
task generate -- 1337 4500 25675327-4500-1337 25675327-1000-12345
```

`generate` reads no capture of the world it builds. It still reads two things from traces: the
stage schedule (which is fixed for each build and size) and the monument rule tables.
`--out FILE.map` writes the result only if the world is complete. If anything is missing, it
names what it lacks and does not write a map. [WORKER-PLAN](docs/deploy/WORKER-PLAN.md) tracks the
remaining dependencies on traces.

### Replay against a capture

```sh
task chain -- --trace ../traces/25675327-1000-12345 --size 1000
task verify:all    # per-stage blame table across the whole corpus
task gate          # everything a change must pass: tests, clippy, golden, mapcheck, verify:all
```

Run `task --list` to see every task.

## Repository layout

```
worldgen/        the port: library, `worldgen` (generate, chain), `worldgen-lab` (investigation tools)
probe/           C# Harmony mod that captures per-stage state from a live server (the oracle)
tools/           bake crates (prefabbake, placementbake) that turn asset bundles into generate's inputs,
                 and the bundle reader they share (rustmap-assets)
scripts/         verify/ capture/ bake/ perf/ native/ decomp/ (most are wrapped by Taskfile.yml)
docs/            spec/ guides/ status/ perf/ deploy/ history/
process-reuse/   experiments on reusing one server process across seeds
```

`snapshots/` is not in the repo: `task decomp:snapshot` decompiles the worldgen source of your own
server install into it, for reading and for diffing on every update.

[worldgen/README.md](worldgen/README.md) covers the crate itself: its stages, the CLI and the
`.map` format.

## Keeping up with updates

When the game updates, `task decomp:snapshot` decompiles the new server, `task decomp:diff` shows
what changed in worldgen, and `task decomp:rot` flags spec quotes that no longer match. After that,
`task lockstep` re-captures the traces. See [DECOMP-DIFF](docs/guides/DECOMP-DIFF.md).

## Documentation

| | |
|---|---|
| **Start here** | [PORT-SPEC](docs/spec/PORT-SPEC.md), then [PORTING-A-STAGE](docs/guides/PORTING-A-STAGE.md) |
| **Specs** | [STAGE-GRAPH](docs/spec/STAGE-GRAPH.md), [PLACEMENT-SPEC](docs/spec/PLACEMENT-SPEC.md), [GJK-SPEC](docs/spec/GJK-SPEC.md), [NATIVE-READING](docs/spec/NATIVE-READING.md) |
| **Method** | [BIT-EXACT-METHOD](docs/guides/BIT-EXACT-METHOD.md), [DECOMP-DIFF](docs/guides/DECOMP-DIFF.md) |
| **Running** | [ENVIRONMENT](docs/guides/ENVIRONMENT.md) |
| **Captures** | [PROBE-RUNBOOK](docs/guides/PROBE-RUNBOOK.md), [PLACEMENT-BAKE](docs/guides/PLACEMENT-BAKE.md), [CAPTURE-GAPS](docs/status/CAPTURE-GAPS.md), [CAPTURE-MATRIX](docs/status/CAPTURE-MATRIX.md) |
| **Status** | [COVERAGE](docs/status/COVERAGE.md) |
| **Performance** | [PERF-CHAIN](docs/perf/PERF-CHAIN.md), [PERF-EROSION](docs/perf/PERF-EROSION.md), [PERF-PLACERS](docs/perf/PERF-PLACERS.md) |
| **Deployment** | [WORKER-PLAN](docs/deploy/WORKER-PLAN.md), [WORKER-HARDWARE](docs/deploy/WORKER-HARDWARE.md), [LINUX-WORKER](docs/deploy/LINUX-WORKER.md), [NATIVE-PORT-SCOPE](docs/deploy/NATIVE-PORT-SCOPE.md) |

Finished or superseded plans are kept in [docs/history/](docs/history/) to show where decisions
came from.

## Legal

This project is not affiliated with or endorsed by Facepunch Studios. *Rust* is a trademark of
Facepunch Studios Ltd.

The repo contains no game binaries, asset bundles, captures or decompiled sources. You need your
own `RustDedicated` install to run anything that touches game data. Short excerpts of
decompiled game code quoted in the specs and in source comments remain Facepunch's, and the license below does
not cover them.

## License

All rights reserved — see [LICENSE](LICENSE). No use, copying or redistribution, commercial or
otherwise, without written permission.
