# worldgen — Rust's map generation, outside the game

Rebuilds Rust's world for a `(seed, size)` and writes the same `.map` the game server would, with
no Unity and no running server. It still loads the game's `RustNative.dll` for the four base layers
(see [Constraint](#constraint)). Every stage is verified **bit-exact** against the probe's per-stage
snapshots; current results are in the [root README](../README.md#status).

Two binaries: `worldgen` (`generate`, `chain`) and `worldgen-lab` (every investigation, oracle and
perf command; `src/lab/`). Each prints its own usage.

```
cargo build --release

# a whole map, reading no capture of the world it builds (bakes wired by scripts/bake/generate.sh)
task generate -- 1337 4500 25675327-4500-1337 25675327-1000-12345

# every stage replayed on the previous stage's output, each boundary scored against a capture
target/release/worldgen chain --trace ../traces/25675327-1000-12345 --size 1000

# stages 1-4 — height, biome, topology, splat
target/release/worldgen-lab layers --seed 12345 --size 1000 --out out/1000-12345
target/release/worldgen-lab layers --seed 12345 --size 1000 --truth ../traces/25675327-1000-12345/snapshots

# stage 10 — erosion
target/release/worldgen-lab erosion --size 1000 --input ../traces/25675327-1000-12345/snapshots \
                                            --truth ../traces/25675327-1000-12345/snapshots
```

Exit code is the number of layers that failed to match under `--truth`, capped at 254; 255 means the
run could not start or finish (bad arguments, an unreadable input).
Flags: `--seed` `--size`, `--out`, `--truth`, `--input`, `--dll`, `--position-y`, `--trig`,
`--threads` (0 = one per core), `--quirks`, `--report`, and the trace flags below.
Environment variables: [ENVIRONMENT](../docs/guides/ENVIRONMENT.md).

## Proving it, and finding out where it broke

A byte-diff of the final map says a 512-iteration feedback loop is wrong, not where. With the probe
run under `MAPX_EROSION_TRACE=hash`, the port is checked against the game's own intermediate state:

```
worldgen-lab erosion --size 1000 --input <snapshots> --truth <snapshots> \
                 --iter-truth ../traces/25675327-1000-12345-erosion/erosion/iterations.txt
#   iters     EXACT  (512 iterations, all six arrays)

# when it is not exact, it names the iteration and the array:
#   iters     iteration 70 of 512 first differs in: flux
worldgen-lab erosion ... --dump-iters 70 --iter-dumps <run>/erosion    # then the cells
```

`--quirks [no-]csum-pairs,ftz,fma-flux,fma-water` toggles each *measured* Burst codegen behaviour
individually, so a game update can re-test them rather than inheriting an assumption.

Functions that are not in the decompiled C# at all (Burst's `acos`, native `Vector3.Slerp`) were
settled the same way, by scoring candidates against the game's own argument/result pairs and then
against designed inputs; the method is [BIT-EXACT-METHOD](../docs/guides/BIT-EXACT-METHOD.md).

## Two float models, in one binary

`math/mathx.rs` is `Unity.Mathematics` as Burst compiles it — genuinely 32-bit, with Burst's own
`sin`/`acos`. `unity/` is `UnityEngine` as **Mono** runs it, and Mono evaluates managed float
expressions at *double* precision, narrowing only at a `float` return, a `float` field store, or a
`float` parameter. That is not a detail: sampling the height map at the game's five river start
points, pure f32 reproduces two and double-with-narrowing reproduces all five.

`unity/slerp.rs` is the third case — native C++ reached through an InternalCall, where float arithmetic
stays float. A port of a managed stage that calls into native code needs both models at once.

## Two kinds of stage

**Delegated (`layers`).** `GenerateHeight`, `GenerateBiome`, `GenerateTopology` and `GenerateSplat`
are each a one-line `DllImport` wrapper over a `RustNative.dll` export. There is no IL to port —
the algorithm is x86-64. That library imports only `KERNEL32` and `PSAPI`, so it runs out of
process, and calling it is the cheapest correct implementation available.

**Ported (`erosion`).** `GenerateErosion` is real managed code: 512 iterations of a shallow-water
hydraulic sim across 14 Unity Jobs, every one of them
`[BurstCompile(FloatMode = FloatMode.Deterministic)]`. Facepunch asking Burst for reproducible
float math is what makes a bit-exact port possible; `math/mathx.rs` exists to match the remaining
`Unity.Mathematics` details, which are load-bearing (`math.min(1, NaN)` is `1`, and
`math.normalize` multiplies by a reciprocal square root rather than dividing).

Deterministic mode also means the *compiler's* math library replaces the platform's, so `sin` and
`acos` are SLEEF's, not libm's — one ulp apart on 27% of this stage's arguments. `csum(float4)` is
a pairwise horizontal add rather than the left-to-right sum the C# shows, and denormals are flushed
to zero. None of that is visible in the decompiled source; all of it is measured (PORT-SPEC §6).

Ported stages are diffed from the *real* stage input rather than from our own upstream output, so a
stage can be validated before everything above it is ported. The probe writes both
`<order>-<Stage>-in/` and `<order>-<Stage>/`.

## Writing the `.map`

`GenerateTextures` hands six layers to `World.AddMap`; `WorldSerialization.Save` wraps them in a
version header, an lz4net `LZ4Stream` at `HighCompression`, and a SilentOrbit protobuf. All three
are in `src/formats/mapfile/`, and the whole container is byte-reproducible — including the LZ4HC
compressed blocks, which means porting lz4net's `Encode32HC` exactly rather than using any LZ4
library.

```
worldgen-lab mapfile --input <file.map>                    # read it, write it, compare bytes
worldgen-lab mapfile --input <file.map> --trace <trace>    # ...with the layers taken from a capture
scripts/verify/mapsweep.sh                                    # every .map on the machine
```

The oracle is a round trip, so it needs no game run: each of the nine reference maps is read,
re-encoded and compared byte for byte (the `round trip` line of every `task mapcheck` row). The
blocks are compressed in parallel and the bytes do not depend on the thread count.

The save-time `timestamp_ms` is wall-clock and cannot be derived; `generate --timestamp` pins it
when two files have to be compared whole.

## Inputs, all derived from (seed, size)

These were the actual unknowns; bit-exactness is what confirms them.

| input | value | source |
|---|---|---|
| stage seed | `worldSeed + stageIndex` | docs/spec/PORT-SPEC.md §3 |
| `TerrainMeta.Position` | `(-size/2, -500, -size/2)` | `TerrainGenerator.CreateTerrain` |
| `TerrainMeta.Size` | `(size, 1000, size)` | same |
| `LootAxisAngle` | `SeedRandom.Range(seed, 0, 4) * 90` | `TerrainMeta.Init` |
| `BiomeAxisAngle` | `loot + Range(-45, 46) + Sign() * 90` | same — three draws, order matters |
| height res | `min(4096, closestPow2(size)) + 1` | `TerrainGenerator.GetHeightMapRes` |
| side res | `min(2048, nextPow2(size / 2))` | `GetSplatMapRes`; also biome/topology/alpha |
| channels | biome 5, splat 8, topology 1 (`i32`) | `Terrain*Map.Setup` |
| `normY` | `size.x / size.y / heightRes` | `TerrainHeightMap.Setup` |
| ocean level | `0` | `WaterSystem.OceanLevel`, captured in `terrain.json` |

`GenerateErosion` takes a `seed` argument and never reads it — erosion is a pure function of the
height and topology maps.

## Cost

Size 4500, seed 1337, `--threads 0` (16 threads), 2026-10-04:

| | in-game | here |
|---|--:|--:|
| stages 1-4 | 1.4 s | about 1.1 s for height, the largest of the four |
| erosion | 65–80 s across traced runs | about 16 s |
| whole map, `.map` written | roughly 5 minutes | about 33 s |

Every in-game figure was taken with the capture probe attached, so it is an upper bound, and
traced runs disagree by 22% on the same stage: read one `stages.jsonl` end to end when comparing
shares. Every figure here is machine-specific, so re-measure rather than trusting it —
`generate --profile` prints the per-stage table. Erosion: docs/perf/PERF-EROSION.md.

`--threads` defaults to 1 and 0 means one per core. Output is identical at any thread count by
construction: every pass writes only its own index and reads only arrays it does not write, so
chunking changes no arithmetic. Scaling is ~4.3x on 16 threads, not 16x, because the workload is
memory-bandwidth bound — and `--threads 12` beats the default 16 by ~6%, so `available_parallelism`
oversubscribes here.

## Profiling

Four levels, deliberately: `cost` says which stage to attack, `--profile` says which pass inside it,
`--bandwidth` says whether that pass can be made faster at all, and `mem` says which array to attack
for bytes rather than seconds.

`task cost` prints per-stage wall time with a cumulative column — the cost to disqualify one seed
at each exit, which is the number a search budget is actually made of. `../docs/spec/STAGE-GRAPH.md` holds
the game's own per-stage `ms` for the same sizes, so a ported stage can be read against its
original.

`--profile` on `erosion` or `cost` adds the split *inside* erosion, summed over all 512 iterations
and sorted by share. The names are the passes in `stages/erosion/passes.rs`, one per Burst job.
At `--threads 0` (16 threads):

| pass | 1000 | 4500 | ns/elem 1000 | ns/elem 4500 |
|---|--:|--:|--:|--:|
| angles | 13.7% | 38.7% | 0.38 | 2.89 |
| flux | 18.4% | 12.1% | 0.51 | 0.90 |
| erode and deposit | 9.8% | 12.9% | 0.27 | 0.96 |
| adjust water | 11.6% | 11.8% | 0.32 | 0.88 |
| transport | 7.9% | 6.5% | 0.22 | 0.49 |
| fill ocean | 19.4% | 6.2% | 0.61 | 1.11 |
| copy back | 8.7% | 5.5% | 0.24 | 0.41 |
| rain + evaporate | 7.5% | 4.1% | ~0.11 | ~0.15 |

Timing is off unless asked for, so the bit-exact path takes no clock reads; the cost when it is on
is two clock reads per pass, ~0.01% of a run.

### Bandwidth

`--bandwidth` adds **GB moved**, **GB/s**, and **of ceil**. ns/elem says whether a pass is
vectorised; this says whether vectorising it further could possibly help. The bytes are *declared*
at the call site — a count of the f32 maps the pass streams, the same way `mem` declares the arrays
it holds — and the denominator is a STREAM triad measured on the same pool in the same run, because
45 GB/s is saturated on a desktop and idle on a server.

Reading it: a pass near **100%** is DRAM-bound, and only less traffic will help it — more threads
certainly will not. **Over 100%** means it is already being served from cache, so there is nothing
there to win. Size 4500, 16 threads, fastest of three:

| pass | GB moved | GB/s | of ceil |
|---|--:|--:|--:|
| flux | 344 | 37.3 | 84% |
| erode and deposit | 309 | 33.7 | 76% |
| adjust water | 344 | 38.7 | 87% |
| transport | 138 | 23.8 | 54% |
| angles | 69 | 17.2 | 39% |
| evaporate | 69 | 41.6 | 94% |
| rain | 69 | 49.1 | **111%** |
| | **1370** | | *ceiling 44.3 GB/s* |

The stage moves **1.37 TB**. The three big passes are at 76-87% of the machine's streaming ceiling,
which is why the thread-scaling sweep found 4 threads and 16 within 1% of each other (PERF-EROSION
§10) and why the tiling project is about traffic rather than arithmetic. `rain` over 100% is the
column working: `water` is 64 MB and L3 is 96 MB, so a read-modify-write of it alone is partly a
cache hit — there is nothing to win there, and the table says so without anyone having to guess.

Two things it will lie about if you let it:

- **Contention.** The ceiling is the best of its reps; a pass rate is the mean over all 512
  iterations. On a loaded machine the numerator falls and the denominator does not, so `of ceil`
  reads low. Take the fastest of a few runs, as with every other timing in this repo.
- **Peak memory.** The probe allocates 192 MB, so `--bandwidth` is deliberately *not* implied by
  `--profile`. At 4500 the stage's 995 MB hides it; at size 1000 the stage peaks at 64 MB and the
  probe would *be* the peak.

Bytes moved is not bytes held, and neither instrument can see the other's quantity: `angle` is 64 MB
held and 69 GB moved — a rounding error in `mem`, a headline here.

`--domains` on the same two commands scans the arguments `transport` casts to `i32` and reports
their range. C#'s `(int)` is `cvttss2si` and Rust's `as i32` saturates, so the two agree only while
the argument stays in range; this says whether it does, for real data, instead of arguing it. It is
an extra full pass per iteration — a diagnostic run of its own. See `src/runtime/domain.rs`.

The same run reports `transport dx`/`dz` and a histogram of the row hop. `transport` is the one pass
whose read radius is not a literal — it is `DT * velocity` — and it reaches 96 rows, which is what
ruled out temporal blocking. See docs/perf/PERF-EROSION.md §13.

### Memory

`worldgen-lab mem --size N` is the same idea for bytes. Every large array is a known element type over a
known cell count, so the table is declared from the size alone — a size this machine cannot run is
still answerable — and sorted largest first with a note saying which arrays are structural and which
are targets.

A declared table cannot tell "I listed everything" from "I forgot an array", so it does not stand
alone. `cost --mem` prints it for a real run and adds an **unattributed** row — measured peak minus
declared — which needs the counting global allocator:

```
cargo build --release --features memprofile
target/release/worldgen-lab cost --seed 1337 --size 4500 --threads 0 --mem
#   declared         total            964.4 MB
#   measured         peak live        991.4 MB
#   unattributed     missing           27.0 MB     <- the ocean index list, whose length is a
#                                                     property of the seed, not of the size
```

The feature is off by default: two relaxed atomics per allocation is nothing against a stage that
allocates fifteen times, but the placers allocate per candidate site and the bit-exact path should
carry no instrumentation it does not need.

The allocator does **not** see the transient inside `realloc` where both buffers are live.
`scripts/perf/mem.ps1` reads the OS commit high-water mark, which does. The two agreeing (991.4 MB
against 995.1 MB at 4500) is what says neither is lying; a large gap between them *is* a doubling
transient, which is a finding rather than an error.

### What the split says, and does not

**Read the two size columns against each other, not just the shares.** The same code is 2-8x worse
*per element* at 4500 than at 1000: the working set is ~840 MB against 96 MB of L3, so at the size
that matters the stage is memory-bound. `angles` degrades worst (7.6x, it reads three rows of the
height map per cell) and is the reason it goes from 13.7% to 38.7% without changing at all. More
SIMD will not move that; a locality change might.

At 1000 the picture is inverted and `fill ocean` leads at 19.4% — it and `copy back` are pure
memory traffic and are the two passes that do not speed up with threads at all.

Neither share table is a target list on its own. Share cannot tell "expensive because it is big"
from "expensive because it is slow", which is what the ns/elem column is for, and a pass whose
ns/elem is flat between the two sizes is one that was never the problem.

`[profile.release]` sets `codegen-units = 1`. Without it the kernels land in a different codegen
unit from the passes calling them and stop being inlined — measured **3.5x** on the whole stage
(5.4 s to 20 s at 1000). Any measurement taken after moving code between modules is worthless until
this is confirmed still set.

`task flame -- <args>` runs the same binary under `cargo flamegraph` for a line-level view when a
pass is slow and the table cannot say why. Needs `cargo install flamegraph` once, and an
**elevated shell** — its Windows backend traces through ETW. `[profile.release]` carries
`debug = "line-tables-only"` so the frames are symbolised; the info goes to the `.pdb`, not the
binary.

## Constraint

`layers` needs Facepunch's `RustNative.dll` on the machine and is x86-64 only, so it cannot ship
into the browser. `erosion` is pure Rust and has no such limit. A full WASM path would need the
native stages reimplemented, with this harness as the differential oracle.
