# Getting a function bit-exact

Six functions have gone from "stuck for a long time" to exact: `GenerateErosion`, `Vector3.Slerp`,
`HeightMapData.GetNormal`, `TerrainHeightMap.GetHeight`, `GenerateRiverLayout` and `GJK.Distance2`.
Each was solved the same way, and each was *stalled* the same way first. This is that method, written down so the next stage costs hours instead of days.

The one-line version: **stop proposing fixes, start producing measurements that name a step.**

## The failure mode this replaces

Every stall looked like this: a plausible hypothesis, a one-line change, a re-run, a score that
moved a little or not at all, repeat. It feels like progress because there is always another
hypothesis. It is not, because the score is a *scalar* — it cannot say which of the twenty
operations in a function is wrong, so every round is a fresh guess from the same list.

Symptoms, all of which happened for real:

- Two "obviously correct" edits in a row that changed the output by zero bytes (they were in dead
  code, and the flag that selected it had never been questioned).
- A hypothesis that fit the observed error magnitude to one significant figure — and was wrong.
- A designed test group scoring 100% while testing nothing, because its inputs all landed in an
  early-out branch.
- A blame table reading zero everywhere, because the winning model routed around the probe points.

## The method

### 1. Read the code before searching for it

If the function is native, it is on disk. Mono resolves `[MethodImpl(InternalCall)]` and
`[FreeFunction]` by name at runtime, so `UnityPlayer.dll` carries a `const char* names[]` array and
a parallel `void* funcs[]` of identical length. Walk one to an index, index the other, disassemble.
`docs/spec/NATIVE-READING.md` has the recipe; it is run by hand.

If it is managed, `ilspycmd -t <Type> <Assembly>.dll` gives the C# — and if the type is not found,
`ilspycmd -l s <dll> | grep -i <name>` gives its real (often nested) name.

A model search can only confirm or reject hypotheses someone thought of. Reading has no such
ceiling. `Slerp` sat at 30% under an 8192-model search; the disassembly showed the dot product sums
its **y** term first and the rotation is a real Rodrigues matrix. Nobody was ever going to guess
either.

Reading does not remove the need to measure. The C# for `NormalizeX` is
`(x - Position.x) * OneOverSize.x`, which says nothing about where the rounding happens — and the
rounding was the whole bug.

### 2. Make the oracle answer, then verify offline

Have the game evaluate inputs the port supplies, dump them, and score candidates offline with no
further game runs. The expensive part happens once instead of once per hypothesis.

Prefer **designed** inputs over recorded ones. Recorded samples exercise the whole function at once,
so a miss cannot be attributed. Designed inputs make chosen steps provably exact and leave one
suspect per group. Assert branch coverage on every designed group — a group that all lands in one
branch scores 100% and means nothing.

### 3. Check the oracle is an oracle

The most expensive mistake in this project is not a wrong fix; it is a *plausible measurement of
nothing*. Four separate times a data source looked like ground truth and was not:

- A designed group whose inputs all took the early-out.
- `paths.json`'s river nodes — post-`Smoothen`/`Resample`, so they are not raw walk samples.
  Only `points[0]` survives untouched.
- `normals.bin`'s positions — the walk *sinks* `y` toward the terrain rather than assigning
  `GetHeight`, so `y` is not a height sample either.
- A freshly captured `heights.bin` scored against the *previous* run's snapshot. Both are real
  ground truth; they are just not ground truth about the same map. **An oracle and the input it is
  scored against must come from one run.** Capture them together (`MAPX_SNAPSHOT` alongside the
  trace) rather than pairing a new dump with a fixture that happens to share a seed.

**Also ask what the comparison can see.** A real oracle scored with the wrong equality is the same
plausible measurement of nothing. Every scorer written before 2026-07-31 compared with `==`, and
`-0.0 == 0.0` is true — so the Slerp, `GetNormal` and `GetHeight` headline numbers could not have
seen a sign-of-zero divergence, in fixtures that contain both signs (`normals.bin` holds 1,393
`+0.0` and 2,091 `-0.0` in `normal.x` alone). `==` also scores a correctly reproduced NaN as a miss.
Score with `bits::Same`, which is `to_bits()` equality; keep `==` for the comparisons the game
itself makes. Re-scoring every fixture under it changed no number — but that is now a measurement
rather than an assumption, which is the whole point.

Before trusting a source, ask what produced each field and whether anything ran after it. A cheap
guard: histogram the error. **One tight population near 1 ulp means rounding. A smooth spread across
decades means it is not an oracle** (or not the bug you think). Both fake oracles above showed a
smooth spread from 1e-3 to 30 and were discarded in minutes rather than pursued for hours.

### 3b. Look for the oracle you already have

Before building a probe, check whether an existing trace answers the question sideways. A trace of a
*shared sampler* is also a trace of its **caller's state**, because the arguments are the caller's
own intermediates.

`heights.bin` was captured to score `GetHeight`. But `GenerateRiverLayout` calls `GetHeight` once at
each walk start and once per step, so the same file is the river walk's raw position stream — in
scan order, at step granularity, before `Smoothen` and `Resample` touch anything. That is exactly
the oracle §3 said the path dump could never be, and it cost no game run: 250,000 walks and
1,106,944 positions were already on disk.

Two details made it usable, and both are worth copying:

- **A sentinel marks the record boundaries.** The stage seeds `position.y = 0` before the first
  `GetHeight`, so `y == 0` separates candidates. Sharpen any such rule against a second invariant —
  `y == 0` alone over-triggered by 1,045 walks, because a sinking walk can land on exactly zero;
  requiring the position also be on the stage's 5 m scan grid gave exactly the expected 250,000.
- **Diff the prefix, not the summary.** Reporting the first divergent *step index* is what turned a
  scalar score into an address.

### 4. Displace one step at a time — the blame table

This is the technique that actually cracks things. Take the misses, and for each intermediate value
in turn, displace it by ±N ulp and count how many misses become exact matches.

- One row explaining ~100% names the culprit outright.
- Saturation (16 ulp explains no more than 4 ulp) says that step is *structurally* wrong, not
  slightly off.
- No row explaining much says two steps are wrong at once — which rules out any one-line fix, and
  is itself worth knowing.

Pin the model first. An unpinned search picks a winner that may bypass the probe points entirely
and reports zeroes that read as evidence.

It found `acos` in `Slerp` (4 ulp explained 100% of misses, saturating at 16 and 64) and it found
`fx`/`fz` in `GetNormal` (≤2 ulp explained 100.00% of 20,000 misses).

**When it cannot work.** The blame table assumes displacing the guilty step moves the output and
displacing an innocent one does not. That fails when the output is a *rounding tie*: if the answer
is out by one ulp, the exact result sat within half an ulp of the boundary, so a nudge to **any**
upstream value flips it. On the river walk every row scored 30–53% at every reach and sign —
`slope`, `turn`, `heading.x`, `heading.y` and the step direction alike. That is not "two steps are
wrong"; it is the table measuring nothing. Two tells:

- Rows are insensitive to the *sign* of the displacement as well as its size.
- The suspects are chained, so a nudge to the first is a nudge to all of them.

There is a second trap specific to iterated state. A displacement left on for every step of a walk
re-converges by luck often enough to swamp the signal — the first table repaired ~10% of walks in
full and *broke* a third of the exact ones. Gate the displacement to the single step where the miss
first appears. That sharpened the numbers and made it clear they were saturated, which is what sent
the work to §5.

When the table saturates like this, stop displacing and solve.

### 5. Recover the true intermediate, then score spellings

Once the blame table names a step, invert the oracle to recover the value the game *must* have had,
and score candidate spellings of that step against it directly. This turns "which of these is right"
into a percentage instead of an argument.

`res - 1` is 4096 — a power of two — so `uv * (res - 1)` is exact and displacing `fx` by n ulps is
displacing `uv` by n ulps. That made 33,304 exact values of `NormalizeX` recoverable, and:

| spelling | matches |
|---|--:|
| `(x - p) * k` all f32 | 0.00% |
| `((x - p) as f32) as f64 * k` | 0.00% |
| `(x as f64 - p as f64) * k`, narrowed once | **99.93%** |
| `(x - p) / size` f32 | 18.64% |

The subtraction is not rounded to f32. That single change took `GetNormal` from 67.646% to
**100.000%** on 1,023,994 samples.

The river walk needed the same move after its blame table saturated. At the first divergent step the
previous position is known exact, so `position.x + direction.x * 4` has exactly one unknown: sweep
`direction` in ulps and ask which value lands on the game's answer. The result was a clean symmetric
core at **±1 ulp** (676 of 953 cases) with a thin tail to ±60 — a one-ulp arithmetic difference in a
value carried across steps, not a structural error. That ruled out `Rotate`, `Vector3.Angle` and the
position update, all of which already matched, and left the expression *feeding* `Rotate`.

Two cautions, both of which cost a run:

- **Search by increasing |ulp|, not from one end.** The set of directions rounding to the target is
  an interval, and a scan from `-64` upward reports its far edge as though it were the answer. The
  first histogram had a spurious spike of 261 hits at exactly `-64`.
- **Carried state hides its own error.** `heading` is updated by a lerp each step, so it can drift
  many ulps while the position stays exact, and only surfaces when a sum lands on a tie. That is the
  tail out to ±60, and it is why the *first divergent step* is not where the bug is.

### 6. Distinguish rounding from structure before touching anything

An ulp on a unit normal is ~6e-8. When the miss histogram put 98% of the mass at 1e-5 and 1e-6, no
choice of rounding mode could ever have closed it, and every precision knob was a waste of a run.
Check the magnitude first; it tells you which kind of bug you have.

Corollary, and it saves whole experiments: **widening a single operation is unobservable.** One
f32×f32 multiply done in f64 and narrowed once gives the identical f32. Precision choices only
matter across *two or more* chained operations. Do not test a one-op knob.

### 7. Two independent input sets, or it is not done

`Slerp` is exact on 240,000 designed triples *and* 200,000 recorded from real terrain. Designed
inputs can flatter a model that happens to fit their geometry; recorded inputs cannot be aimed at a
branch. Passing both is the claim.

### 8. When every input is eliminated, the bug is the code path

§4–§7 all assume the *shape* of the computation is known and one of its **inputs or roundings** is
wrong. The procobj raycast broke that assumption, and cost days before it was noticed, so the exit
condition is worth writing down.

The residual was 1–2 ulp on ~16% of cells — the exact signature §6 says is a rounding difference.
Six experiments ran, each eliminating one input, each with a control that had to fail:

| what it eliminated | how | result |
|---|---|--:|
| our arithmetic | compile PhysX itself via FFI and call it on the same inputs | agrees 8098/8098 |
| the capture | score every field against a second capture of the same world | 0 of 8498 disagree |
| the pose as a map | least-squares affine fit of `localImpact -> their point` | pivot ratio 1.02–1.46 |
| the pose's last bits | coordinate descent over the ten pose/scale floats, ±2 ulp | 0 of 19 conclusive |
| the vertices | per-component ulp fit on even cells, judged on odd | held out **fell** 83.8 → 80.1% [^recon] |
| FMA / association | nine contraction and grouping variants | all ≤ 85.4% |

[^recon]: Those two numbers are stale in their *magnitude* and were measured through a defect worth
    recording on its own. `reconstruct_y_with` — the function every one of these searches targets —
    was left on the RTree association when the live path moved to BV4, so each search was quietly
    paid to compensate for an 83.75% reconstruction. Re-run after fixing it, the vertex search moves
    **zero vertices on every object, 100% held out**: a cleaner negative in the same direction, and a
    reminder that when you fix an arithmetic spelling you must grep for every copy of it. The
    diagnostic path is the one that misleads silently, because nothing scores it.

Every one negative. That is not six failures; it is a **proof by elimination** that the inputs are
right, and the only thing left is which code is running on them. It was: PhysX ships two midphases,
the game cooks BVH34 (BV4) and everything here was modelled on BVH33 (RTree), and the two associate
the barycentric reconstruction differently.

```cpp
RTree, GuMidphaseRTree.cpp:357   localImpact = (1.0f - u - v)*lp0 + u*lp1 + v*lp2
BV4,   GuBV4_Raycast.cpp:287     LocalPtV = u*p1;  += v*p2;  += w*p0     // p0 LAST
```

Three things generalise:

- **A hypothesis that survives every input test is about the code path, not the data.** Stop varying
  the numbers and ask what selects between implementations — a cooking format, a build flag, a size
  gate, an `idtScale` branch. Reaching for a seventh input experiment is the failure mode.
- **A negative bounds the next experiment.** The affine fit did not just say "the pose is fine"; the
  chain-recomposition run put a number on it — a 2-ulp pose error costs 61 points of score, and the
  residual was worth 5. That is what made "the pose is not it" a *bound* rather than an opinion, and
  it is why the search moved on. Fit on half the cells and judge on the other half, so a fit that is
  merely absorbing noise announces itself by scoring worse held out (it did).
- **Read the code under the comment.** BV4's own comment on line 286 still quotes the RTree
  expression. Anyone reading the source for the answer reproduces the bug exactly. This is
  `docs/guides/DECOMP-DIFF.md`'s literal-quote rule applied to third-party source.

State the bar before looking. `ulpsearch::Search::conclusive` (d23afc2:worldgen/src/cli/ulpsearch.rs) requires ≥99% before a displacement
counts as an explanation, and `control` requires the deliberately-wrong variant to fail. Both were
written before the numbers came back, which is what makes 0-of-19 a result instead of a shrug.

### 8b. Score the strict target, and prefer the principled candidate to the fitted one

The tail of the same residual is worth its own note, because the search that *could* move found the
wrong answer and the search that could not move was the honest one.

After the fix, nineteen of twenty objects were bit-exact and one — object 15 — missed all 400 of its
cells. Its mesh is byte-identical to object 11's, which is perfect, so the transform was the only
thing left. Two targets were available, and they behave completely differently:

| target | why | what it did |
|---|---|---|
| reconstructed `y` | a cell flips when a displacement crosses a rounding boundary — **has a gradient** | descent climbed to 84% held out, on a pose that was wrong |
| `u` and `v`, both bit-exact | all-or-nothing — **no gradient at all** | 0 of 400 everywhere; the descent never left the plateau |

The `y` fit even passed its held-out check (29 → 168 of 200), because a pose a couple of ulps from
the true one really does repair most of a smooth target. Held-out validation catches *overfitting*;
it does not catch *converging on the wrong basin*. The strict target does — and the answer came from
neither search but from the one candidate with a reason behind it, the pose recomposed from the
object's ancestor chain, which reproduced all 800 barycentrics it was never fitted to.

Three rules:

- **Where a strict target exists, score it too.** `u`/`v` bit-exact cannot be reached by luck, so it
  is the only column that can distinguish "nearly right" from "right". A smooth target will always
  offer a number; that is its weakness, not its strength.
- **A gradient search reports a nearby wrong answer as confidently as the right one.** A plateau
  reporting zero is not a failed measurement — it is the measurement saying the answer is not in the
  box.
- **Rank candidates by provenance.** A displacement found by descent, a value read from source, and a
  quantity recomposed from the capture are not equal evidence, whatever they score.

The finding itself is a capture result: the leaf `Transform` readback and the composition from the
hierarchy are different roundings of one pose, they agree on nineteen objects, and on the twentieth
the readback is not what the engine held. Same class as the `-0.0` fixtures and `landmarks.json`'s
rotations — **a readback records a decomposition of the answer, not the argument**.

## Precision knobs settled by measurement

Recorded so they are not re-litigated. Each was scored, not reasoned about.

| site | form | evidence |
|---|---|---|
| `TerrainMeta.NormalizeX` | f64 throughout, narrowed once | 99.93% of 33,304 recovered values; the f32 subtraction scored 0% |
| `HeightMapData.GetHeight01` bilinear | f64, narrowing **only** at `num12` | 100.000% of 1,106,944; every other split scored 88.8% |
| `cell_normal` gradient + normalise | f64 | 67.6% vs 59.1%, and 100% once `NormalizeX` was fixed |
| `Mathf.Lerp` / `LerpUnclamped` | wide, narrowed at the return | 5,834 → 953 divergent walks; removed the whole `y` column |
| `Vector3.Lerp` / `Vector2.Lerp` | wide per component, narrowed at the field store | the last river residual; `from + (to - from) * t` rounds three times |
| `Rotate`'s argument | wide, narrowed at the call | 953 → 0 divergent walks |
| `Vector2Ex.Rotate` body | f32 (`f`, `num`, `num2` are all locals) | matched already; ruled out by reading |
| `Vector3.Angle` | f32 at each local, wide across the final multiply | matched already; ruled out by reading |
| any single f32 operation | irrelevant | f32×f32 in f64 narrowed once is the identical f32 |
| `EulerToQuaternion`'s half-angle trig | native `sinf`/`cosf`, **not** `(float)Math.Cos(double)` | 4 of 6 components across 3 recorded rotations were 1 ulp out under the double form; see PLACEMENT-SPEC §0 |
| `Vector3.Slerp`'s y-first add order | irrelevant | IEEE `+` and `*` are commutative; only association is not. The 30% → 100% jump was the Rodrigues matrix alone |

An earlier row here claimed `Mathf.Lerp` was f32 because "it changed no byte of river output either
way". That was measured against an oracle too coarse to see it — the river diff at the time was
dominated by errors 1e-3 and larger. **A null result is only as strong as the oracle that produced
it**; re-test the knobs you dismissed once a sharper oracle exists.

### The rule these are all instances of

**Mono evaluates a float expression in double and rounds only where the value must become a
`float32` again.** Those places are:

| narrowing point | example |
|---|---|
| store to a `float` local | `float num12 = (h2 - h) * t + h;` |
| store to a `float` field | `result.x = a.x + (b.x - a.x) * t;` in `Vector3.Lerp` |
| argument to a `float` parameter | `normalized.Rotate(sin * inv * 60f)` |
| the `return` of a float-returning method | `Mathf.Lerp`, which has no locals at all |
| the getter of an expression-bodied property (a return) | `public float StartOffset => Length * n / m;` — spelled f32, one ulp reached 4500/555 as an 8-ulp `t` in `GetTangent` (2026-10-03) |

A field-like name hides the last row. When every downstream op is exact on the port's inputs, sweep
the inputs wider than ±1 ulp and walk *up* the chain: a 1-ulp upstream value can be several ulps of a
derived fraction.

Everywhere else — subexpressions, operands, intermediate products — stays wide. Read the C#, mark
those four, narrow there and nowhere else.

"Locals" was the first form of this rule and it is too narrow; three of the four river fixes were
the other three rows. `Mathf.Lerp` is the clearest case: its whole body is one expression with no
local, so nothing inside it rounds, and writing it in f32 put a wrong ulp on `y` at 4,976 of 5,834
first divergences. Widening it removed the `y` column from the histogram entirely.

The converse matters just as much: a call boundary **does** narrow, which is why
`Mathf.InverseLerp`'s quotient rounds before `Clamp01` sees it, and why the product handed to
`Rotate` narrows once at the call rather than after each multiply.

`GetHeight01` is the clean demonstration. Its body is two statements:

```csharp
float num12 = (height2 - height) * num6 + height;
return ((height4 - height3) * num6 + height3 - num12) * num7 + num12;
```

`num12` is a local, so it rounds. The upper row is a *subexpression of the return* and does not.
Narrowing both rows scores 88.798%; narrowing neither scores 89.099%; narrowing exactly the one
local scores **100.000%**. Structurally identical code, three different answers, and only reading
which values are locals picks the right one.

Corollary: `x - p` inside `(x - p) * k` is not a local, which is why `NormalizeX` does not round its
subtraction. Same rule, and it was found the hard way first.

## Checklist

1. Can I read this function? Native → ICall table. Managed → `ilspycmd`.
2. Does a trace I already have record this function's inputs as somebody else's intermediates?
3. What produced every field of my ground truth, and did anything run after it?
4. Histogram the error: one tight population, or a spread across decades?
5. Is the miss magnitude near 1 ulp of the output, or decades above it?
6. Blame table over every intermediate, model pinned, at two reaches, gated to one step. If every
   row scores alike at both signs, the output is on a rounding tie — skip to 7.
7. Recover the named intermediate's true value; score spellings as a percentage.
8. Mark the four narrowing points in the C#. Narrow there and nowhere else.
9. If every input has been eliminated with a control, stop varying data and ask which *code path*
   runs — and read the code under the comment, not the comment.
10. Verify on a second, independent input set before calling it done.

## Where this leaves the port

| function | state | evidence |
|---|---|---|
| `GenerateErosion` | exact | 512 iterations, all six arrays, final height |
| `Vector3.Slerp` | exact | 240,000 designed + 200,000 recorded |
| `acosf` (player's CRT) | exact | as above, every branch |
| `HeightMapData.GetNormal` | exact | 1,023,994 recorded |
| `TerrainHeightMap.GetHeight` | exact | 1,106,944 recorded |
| `GenerateRiverLayout` | exact | 250,000 walks / 1,106,944 steps; 5 paths, 1,364 nodes, two traces |
| `GJK.Distance2` / `OBB.SqrDistance` | exact | 140,000 designed pairs, 7 groups, all 100% |
| `Quaternion.Euler` / `EulerToQuaternion` | exact | 3 recorded rotations, 6 components; native `sinf`/`cosf`, not `Mathf.Cos` |
| `PlaceMonuments` @ 13/15/17/19 | exact | 53,118 draws, 1,796 scored candidates incl. rotation and scale, 8 placements |

Every stage implemented so far is bit-exact, and every number above is scored with `to_bits()`
equality — see §3 on why `==` was not good enough. The remaining six layout stages need the monument
list from step 4 before they can be attempted; `PlaceMonuments` itself is exact only for the four
pre-placement-map orders, and two of its gates are counted rather than ported (PLACEMENT-SPEC §5).
