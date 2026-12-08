# Porting one stage

The whole-pipeline captures make every stage an independent job: it is scored against the state the
game actually had at its own boundary, so nothing before it needs to be ported first. This is the
briefing for that job. Read [BIT-EXACT-METHOD.md](BIT-EXACT-METHOD.md) first — it is the method;
this is the mechanics.

## The two captures

| trace | seed | size | absolute path |
|---|--:|--:|---|
| 1000 | 12345 | 1000 | `C:\Users\Hexay\rust-map-explorer\rust-seed-reversal\traces\1000-12345-all2` |
| 4500 | 1337 | 4500 | `C:\Users\Hexay\rust-map-explorer\rust-seed-reversal\traces\4500-1337-connect` |

At 4500 use `-connect`, not `-all2`. It is the same seed, size and build, plus each placed
monument's `TerrainPathConnect` world transform — the field `GenerateRailLayout` and "Trail Layout"
need, and without which those two rows fail on a capture that simply cannot answer them. `-all2` is
otherwise identical and still scores everything else. The older `-all` pair carries neither
`monuments.json` nor `procgenNodes`, so the layout stages error out against it rather than
answering.

Never write to, move or delete anything under `traces/` — these cost live server runs and several
are not reproducible once the game updates.

**Check your stage has an oracle before you start.** `py -3 scripts/capture/layers.py traces/4500-1337-connect`
prints which layers each stage moves; eleven move nothing at either size, and roughly sixty more
write terrain through prefab rule data no capture holds. [CAPTURE-GAPS.md](../history/CAPTURE-GAPS.md) lists
both sets and what a capture would have to carry to unblock them. A stage in either set is not a
porting job today.

**The regression sweep is `verify.ps1` against the two captures.** It discovers every boundary in
the trace and runs whatever `registry.rs` implements, so a newly registered stage appears with no
edit to the script:

```
pwsh -File scripts/verify/verify.ps1 -Trace traces/1000-12345-all2 -Seed 12345 -Size 1000
pwsh -File scripts/verify/verify.ps1 -Trace traces/4500-1337-connect  -Seed 1337  -Size 4500
```

A row can come back `STALE` rather than `FAIL`: the trace is from a build the port no longer
targets, so the row is reported and not counted. `$PortBuild` at the top of the script is the build
this port is a port of.

**Size 1000 has no rivers and no rails.** Thirteen of the twenty-five portable stages leave every
captured layer byte-identical there, so a port that returned a copy of its input would score
`bit-exact`. For those stages **only the 4500 run is evidence**. Each assignment says which.

**Orders differ between captures** — Road Texture is 83 at 1000 and 84 at 4500; Ocean Topology is
345 and 7214. Never compute an order from a `docs/spec/STAGE-GRAPH.md` row index: the `2*#+1` rule breaks
after row 80 and collapses entirely once the unseeded object tier starts firing. Take orders from
the assignment, or from `stages.jsonl` in the trace you are using.

## What you write

Exactly two new files, plus two appended lines:

```
worldgen/src/stages/<stage>.rs          the implementation
worldgen/src/stages/<stage>/tests.rs    unit tests pinning any non-obvious primitive
```

- one `pub mod <stage>;` line in `worldgen/src/stages.rs`
- one entry **appended to the end** of `all()` in `worldgen/src/stages/registry.rs`

A stage in a family the class name marks — `GenerateRoad*`, `GenerateRail*`, `GenerateRiver*`,
`PlaceDecor*` — goes in that family's directory instead (`stages/road/<stage>.rs`, declared in
`stages/road.rs`). Code two stages share is not a stage: it belongs in `worldgen/src/stagekit/`,
which never imports `stages`.

Do not re-sort `all()` and do not edit other entries — appends merge, mid-file edits conflict, and
several stages are ported in parallel. Touch no other file; if you think you must, stop and say why.

## The contract

`StageCtx` gives you the world as the stage found it: `terrain`, `seed` (this order's `seedIn` —
stages take it by value and do not chain, PORT-SPEC §3), `input` (the maps), `fields` (the stage's
scene-serialised instance fields for this order), and `input_dir` (the resolved `-in` snapshot, for
`path::dump::read(dir, kind)` and `landmarks::read`).

`StageOut` is what you claim to have written — only the layers you set are diffed. **Claiming
nothing is a failure, not a pass**, precisely because of the size-1000 problem above.

### Paths: singular kinds, and claim all of them

`PathDump` kind keys are **singular**, exactly as `paths.json` spells them: `"River"`, `"Road"`,
`"Rail"`, `"Powerline"`. `path::dump::read` matches the string literally, so a plural reads zero paths
and tells you nothing is there.

Claim **every** path of that kind in the `-out` snapshot, not only the ones your stage added —
`path::dump::diff` compares per index, so a pass-through path you drop is a count mismatch.
`GenerateRailLayout` at order 51 must return 6 rails: its own 5 plus the ring's, untouched.

### Your input may not be your boundary

The snapshots hold the maps, and the maps are quantised: height is `i16`, where one step is 0.03 m.
A stage that consumes something an earlier stage computed in *float* cannot recover it by
differencing two snapshots — the quantisation is three decades above the signal.

`GenerateErosionSplat` is the known case: `GenerateErosion` parks a float height delta in a static
at order 21 and the splat stage reads it 120 orders later. The port re-runs erosion from *its* `-in`
snapshot to regenerate it, which is what `StageCtx.trace` is for.

If your stage's numbers do not come out and the input looks like it should have been float, check
whether an earlier stage handed it over through a static rather than through a map. Say so in your
report — it is a property of the pipeline worth writing down, not a defeat.

## Getting the C#

**Read `snapshots/src/` first — do not shell out.** Every stage class and its transitive callees are
committed there as ILSpy output, so use Glob/Grep/Read:

```
snapshots/src/Assembly-CSharp/<Class>.cs
snapshots/index/Assembly-CSharp.idx        # one line per declaration, whole assembly
```

The index is the type-name lookup: grep it instead of guessing at `-t` and instead of `-l class`.
Nested types live inside their parent's file, so `DistanceInfo` is in `PlaceMonuments.cs`.

Only when a type is outside the committed closure (or in an assembly we do not snapshot, e.g.
`Rust.Data.dll`) fall back to:

```
ilspycmd -t <Class> $env:RUST_MANAGED_DIR/Assembly-CSharp.dll
```

`snapshots/BUILD.txt` records which build the snapshot is of. If it does not match the build your
trace came from, say so rather than porting against the wrong vintage.

If the stage bottoms out in native code, [NATIVE-READING.md](../spec/NATIVE-READING.md) has the recipe —
report it rather than guessing at the algorithm.

## Transcribe, do not reimplement

Each of these has already cost this project days:

- **Find out who compiled your call site before you transcribe any float maths.** `task decomp:regime
  -- <Type>.<Method>` answers this mechanically: it lists every call site as BURST or Mono with the
  `FloatMode`, and names the `[BurstCompile]` jobs the type dispatches. Two regimes means two correct
  transcriptions. It searches *call sites*, so it cannot see a Burst job that **re-implements** the
  logic instead of calling it — `GenerateErosionSplat` never calls `SetSplat`, it dispatches
  `PaintSplatJob`; that is why the job list is printed too. Mono evaluates
  every float expression in double and rounds only on a store to a float local; Burst evaluates in
  f32 throughout. A method called from both therefore has *two* correct transcriptions, and
  `[BurstCompile]` on the calling job is the only way to tell which you need. Three cases so far:
  `TerrainSplatMap.SetSplat` (`splatmap::Eval::{Burst, Mono}` — forcing Mono on
  `GenerateErosionSplat` costs 11 bytes of 33.5M at 4500), `BitUtility.Float2Short` (Mono's
  `(short)(f * 32766f + 0.5f)` is not `mathx::float2short`, which spells the Burst FMA — this was
  the entire River Terrain miss), and `mathx`'s `Trig` modes. Match *where the C# stores*, not just
  what it computes.
- **Rust's `as u8`/`as i16` saturate; C#'s casts wrap.** Go through `as i32 as u8` where the value
  can exceed the range — a splat weight rescaled above 1.0 must come out as 50, not 255.
- **Never introduce an FMA.** Rust compiles with `-ffp-contract=off`; fusion must be spelled
  `mul_add`, and only where the original fuses. See the `--quirks fma-*` switches in erosion.
- **Never reassociate.** `(a+b)+c` is not `a+(b+c)`.
- **Use the existing helpers**: `mathx` (NaN-correct `fmin`/`fmax`, Burst `Trig`), `terrain`
  (resolutions, normalisation), `normals` (bit-exact `GetNormal`), `flags`/`spawnfilter` (topology
  masks), `curve`, `quat`, `lookrotation`. Writing a second one of these is how two subtly different
  answers enter the codebase.

## Proving it

```
cargo build --release --manifest-path <worktree>\worldgen\Cargo.toml
<worktree>\worldgen\target\release\worldgen-lab.exe stage --order <o1000> --trace <1000 trace> --size 1000
<worktree>\worldgen\target\release\worldgen-lab.exe stage --order <o4500> --trace <4500 trace> --size 4500
```

Both must print `EXACT` for every layer claimed, and `bit-exact`. A stage that passes at 1000 and
fails at 4500 is not ported.

**If you cannot reach EXACT, report the blame data** — bytes differing, max element delta, first
differing offset, and your best diagnosis. That is a legitimate and useful outcome. Never weaken a
check, edit the runner, edit `verify.ps1`, or touch a fixture to make a stage pass: a wrong stage
reporting `bit-exact` is far worse than an honest failure, because everything downstream inherits it.

### Before diagnosing a residual, check whether the trace can answer at all

A capture-vintage gap and a port bug are indistinguishable in the score. `GenerateRailLayout` prints
four nodes at 6.8e-5 against `traces/4500-1337-all2` and is bit-exact against `traces/4500-1337-connect`
**from the same binary** — the older capture has no `pathConnects` in `landmarks.json`, so the port
falls back to recomposing a value it should read back. That residual was written up as an open maths
bug and stood for two days.

`stage` now prints a `note:` line when the port took a lesser path because a field was absent — what
was missing, what it did instead, and what would supply it. **A residual under a note is not evidence
about your code.** Re-run against a capture that carries the field before diagnosing anything.

A note can also appear under `bit-exact`, which means the green was reached on a fallback and the
capture never tested the good path.

When you add a fallback of your own, register it: `worldgen::degraded::note(field, site, effect,
remedy)`. Notes dedup on the field, so it is safe to call per element. The rule that earned this —
**prefer a value the engine computed over one you recompose.** Unity's `Transform.position` walks the
ancestor chain with local matrices; no spelling of the root-relative triple reproduces it, and seven
were scored before the answer turned out to be a new measurement rather than a better formula.
