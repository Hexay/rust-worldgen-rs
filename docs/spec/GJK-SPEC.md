# `OBB.SqrDistance` / `GJK.Distance2`

Reversed from `Rust.Global.dll` (managed) and `Plugins/x86_64/lib_burst_generated.dll` (native).

**Ported and bit-exact** (`worldgen/src/unity/gjk.rs`): **140,000 / 140,000** against the game's answers,
every one of the seven designed groups at 100% — first measured at 120,000/120,000 over six groups
on 2026-07-30, re-measured against a fresh capture on 2026-07-31 after the `witness` group and the
`EulerToQuaternion` fix. Everything below transcribes as written — the three places a reader would
be tempted to tidy (the corner association, the support tie rule, the `(s*s)/num` tail) were each
measured to cost real misses.

> **The questions are generated, the answers are captured — bind them.** `verify.ps1` rebuilds the
> pairs from `designed_pairs()` each run, so nothing but convention ties them to a months-old
> `gjk-out.bin`. That broke once: `rotated`, `monument` and `witness` build their boxes with
> `Quat::euler`, and the single-precision `EulerToQuaternion` fix (PLACEMENT-SPEC §0) moved all
> three, which presented as a 99.6% port regression in groups that were in fact fine. Captures now
> write `gjk-in.sha256` alongside the answers and a mismatch reports SKIP, not FAIL. Recapture:
> `worldgen-lab gjk --out <f>` then
> `pwsh scripts/capture/probe-run.ps1 -Seed 1337 -Size 4500 -Name gjk-witness -GjkInput <f>`.
> The oracle belongs to no seed or size — the pairs are constructed, not sampled — so it lives in
> `traces/gjk-witness/` and gets its own `verify:all` row.

`OBB.SqrDistance(OBB)` is a one-line forward to `GJK.Distance2`, which is a genuine Burst
direct call — on a dedicated server the **native** body runs, not the C# reference. The native
body is a literal, non-reassociated translation of the C#: f32 throughout, no FMA, no doubles,
default MXCSR (round-to-nearest-even, denormals on). The SSE4 and AVX2 variants are bit-identical
to each other and to the managed code. So the C# can be ported directly, in true f32 —
this is the Burst regime, not the Mono one.

## OBB

Field order is also the native layout: `rotation`(0x00) `position`(0x10) `extents`(0x1C)
`forward`(0x28) `right`(0x34) `up`(0x40) `reject`(0x4C). GJK reads only `position`, `extents`,
`forward`, `right`, `up` — `rotation` and `reject` are never touched.

<!-- spec: Rust.Global/OBB#OBB,SqrDistance @ 26b30b1258f9 -->
The `(position, scale, rotation, bounds)` constructor stores `rotation` as given; offsets
`position` by the rotated, per-component-scaled bounds centre; sets `extents` to the
per-component-scaled bounds extents; derives `forward`, `right` and `up` by rotating the three
unit axes; and sets `reject` to the squared magnitude of the new `extents`. The scale is applied
to the centre before the rotation, never after. Transcribed as `Obb::new` in
`worldgen/src/unity/gjk.rs`.

`SqrDistance(OBB other)` does nothing but call `GJK.Distance2` with `this` and `other`, both by
`in` reference — `Obb::sqr_distance` and `distance2` in the same file.

## The algorithm

```
Distance2(a, b):
    A = corners(a); B = corners(b)                  # 8 each, see below
    d0 = support(A, +up) - support(B, -up)
    simplex = { a: d0, size: 1 }
    Direction = simplex.a;  ScaledDistance = |simplex.a|²;  num = ScaledDistance
    for i in 0..32:
        w = support(A, -Direction) - support(B, +Direction)
        p = dot(simplex.a - w, Direction)
        if p * |p| < 1e-8f * num: break
        push w into b/c/d by current size; size += 1
        SolveDistance()                              # Point/Line/Triangle/Tetrahedron
        num = |Direction|²
        if size == 4: ScaledDistance = 0; break      # origin enclosed
    return num == 0 ? 0 : (ScaledDistance * ScaledDistance) / num
```

`Direction` is an *unnormalised* outward normal and `ScaledDistance` a dot product against it,
which is why the tail is `d²/|n|²` rather than a normalise. Result is a squared distance; `0` for
overlapping or touching boxes.

`support(V, d)` scans the 8 vertices, keeping the running best on strict `>` — so ties keep the
**earlier** vertex, and NaN keeps the old. Initial best is `float.MinValue`, initial result
`Vector3.zero` (returned if every dot is NaN).

The Minkowski support is `GetSupportingVertex(A, B, dir) = Support(A, dir) - Support(B, -dir)`;
the loop passes `dir = -simplex.Direction`, so `B` is queried with `-(-Direction)`. That is two
IEEE sign flips, exact, but the operand handed to `Support` is the negated-twice value — matters
only if you try to hoist it.

The loop bound is written `for (int i = 0; (float)i < 32f; i++)`: an int-to-float compare, exact
for i ≤ 32, so it is plainly 32 iterations.

### Corner order and association — do not reassociate

```csharp
vertices[0] = position + right*ex + up*ey + forward*ez;
vertices[1] = position + right*ex + up*ey - forward*ez;
vertices[2] = position + right*ex - up*ey + forward*ez;
vertices[3] = position + right*ex - up*ey - forward*ez;
vertices[4] = position - right*ex + up*ey + forward*ez;
vertices[5] = position - right*ex + up*ey - forward*ez;
vertices[6] = position - right*ex - up*ey + forward*ez;
vertices[7] = position - right*ex - up*ey - forward*ez;
```

The accumulation is strictly `((position ± rx) ± uy) ± fz`, three roundings in that order, and the
native code preserves it for all eight corners.

### Simplex reduction

`Simplex` is a top-level `internal struct` with fields in this order: `a b c d` (Vector3),
`size` (int), `Direction` (Vector3), `ScaledDistance` (float). `SolveDistance` is a plain
dispatch on `size`:

<!-- spec: Rust.Global/Simplex -->
```csharp
public void SolveDistance()
{
    switch (size)
    {
    case 1: Point();       break;
    case 2: Line();        break;
    case 3: Triangle();    break;
    case 4: Tetrahedron(); break;
    }
}
```

<!-- spec: Rust.Global/Simplex#Point,Line,Triangle @ c48dac7603f1 -->
**`Point()`** sets `Direction` to `a` and `ScaledDistance` to the squared magnitude of
`Direction`.

**`Line()`** takes the edge `b - a` and compares the dot of `-a` with that edge against the
edge's own squared length. If the dot is `>=` the length the origin lies past `b`: `size` drops to
1, `a` takes `b`, and `Point()` runs. Otherwise `Direction` is the double cross — the edge crossed
with `a`, crossed again with the edge — and `ScaledDistance` is the dot of that `Direction` with
`a`.

**`Triangle()`** works from `c`, the newest point. It forms the two edges `a - c` and `b - c`, the
face normal as the cross of the `b` edge with the `a` edge, and two in-plane perpendiculars: the
`b` edge crossed with the normal, and the normal crossed with the `a` edge. The first
perpendicular is dotted with `b`, the second with `c`, and the two signs pick one of three
outcomes:

1. First dot `< 0f`: if the second dot is `>= 0f`, or the `Det` of (normal, first perpendicular,
   `c`) is `< 0f`, `a` takes `b`. Either way, fall to the line reduction.
2. First dot not negative and second dot `>= 0f`: the origin projects inside the face. Take the
   dot of `c` with the normal; if it is negative, swap `a` and `b` and negate both the normal and
   the dot (the dot as a subtraction from `0f`). `Direction` is the normal, `ScaledDistance` the
   dot, and the method returns with `size` still 3.
3. First dot not negative and second dot negative: fall to the line reduction with no relabel.

The line reduction is `b = c`, `size = 2`, then `Line()`. The short-circuit in outcome 1 matters:
the determinant is not evaluated when the second dot already passes.

Exact operand order: `worldgen/src/unity/gjk/simplex.rs`, `Simplex::point`, `Simplex::line`,
`Simplex::triangle`.

`Det(a, b, c) = Dot(Cross(a, b), c)`:

<!-- spec: Rust.Global/Simplex -->
```csharp
private static float Det(Vector3 a, Vector3 b, Vector3 c)
{
    return Vector3.Dot(Vector3.Cross(a, b), c);
}
```

### `Tetrahedron()` — highest-risk region

Every test in this method is a `>= 0f` (or `>= -1E-05f`) comparison on a raw dot/determinant of
unnormalised f32 quantities, so **a one-ulp difference in any of them flips a branch** and changes
which face survives into `Triangle()`. Nineteen sign tests total in the worst case: 3 for the
enclosure test, 3 more dots against `d` (the base tests), 6 determinants against `d`, and 3
further dots against `d` in the edge case.

<!-- spec: Rust.Global/Simplex#Tetrahedron @ 4211da369541 -->
`d` is the newest point; `a b c` is the base. In order:

1. **Enclosure.** Take the three base-pair normals — the crosses of `(a, b)`, `(b, c)` and
   `(c, a)` — and dot each with `d`. If all three are `>= -1E-05f`, set `Direction` to zero and
   return. Nothing else is written.
2. **Base tests.** The same three dots, computed again, each tested `>= 0f`.
3. **Apex edges and side normals.** The edges from each base vertex to `d` (`d - a`, `d - b`,
   `d - c`), and one normal per side face: the cross of the `a` and `b` edges (face `ab`), of the
   `b` and `c` edges (face `bc`), and of the `c` and `a` edges (face `ca`).
4. **Six determinants.** Each side face gets two `Det(…, …, d) >= 0f` tests: one with the face
   normal first and the face's first edge second, one with the face's second edge first and the
   normal second. Each apex edge therefore appears in exactly two determinants, one from each face
   that shares it.
5. **Face case.** A side face is selected when both of its determinants pass and the base test
   for the matching pair fails (`ab` ↔ the `(a, b)` normal, and so on). If any face is selected
   the relabel is chosen by priority, not by which face came first: `bc` selected → `a = b`,
   `b = c`; otherwise `ca` selected → `b = c`; otherwise (`ab` alone) no relabel.
6. **Edge case**, only when no face is selected. Three more tests, the dot of each apex edge with
   `d`, `>= 0f`. An edge is selected when both determinants it appears in **fail** and its dot
   passes. If any edge is selected: `a = b`, `b = c` — the same relabel for all three. If none is,
   nothing is relabelled.
7. **Always**, on every path but the enclosure return: `c = d`, `size = 3`, then `Triangle()`.

The argument order inside each cross and determinant is the port's:
`worldgen/src/unity/gjk/simplex.rs`, `Simplex::tetrahedron`.

Things that look like bugs and must be ported anyway:

- The base tests of step 2 **recompute** the three dots the enclosure test of step 1 already
  holds. Same values, no rounding difference — but keep the recomputation if you mirror the native
  code's instruction sequence; it is free to fold.
- In the edge case (step 6) all three edge conditions take the *same* action (`a = b; b = c`).
  In the canonical reference implementation these are three distinct edge cases with three
  distinct relabelings. Rust's version collapses them. Do not "fix" it.
- The enclosure early-return sets **only** `Direction = Vector3.zero`; it does not touch
  `ScaledDistance` and does not change `size`, so `size` stays `4`. `SolveDistanceSimplex` is what
  then sets `ScaledDistance = 0f` and breaks. Every other path ends at `size = 3` + `Triangle()`,
  so `size == 4` on return is exactly the enclosure signal.
- `Direction = zero` means the caller's `num = SqrMagnitude(Direction)` is `0f`, so `Distance2`
  returns the `0f` literal, not `0*0/0`.

## Rounding notes

- `Vector3.Dot` is `(x*x' + y*y') + z*z'`, left to right. `Cross` is three `a*b - c*d` pairs.
- Termination is `!(num2 * Mathf.Abs(num2) < 1E-08f * num)`; NaN falls through to "keep going".
- The tail is `(s*s)/num`, **not** `s*(s/num)`.
- `-0f != 0f` is false, so `-0f` also returns `0f`.
- `GJK.Distance` (not `Distance2`) additionally does `1f / Mathf.Sqrt(num)` then multiplies —
  two roundings, and `Mathf.Sqrt` compiles to a double `sqrt` with a round trip through float.
  Don't fuse it into `ScaledDistance / sqrt(num)`. `Distance2` avoids all of that. Note the
  reciprocal is computed **before** the `num != 0f` guard, so the `num == 0` path evaluates
  `1f / 0f = +inf` and discards it; harmless, but don't sink it into the branch if you are
  matching the native instruction stream.
- `Vector3.SqrMagnitude(Direction)` in the tail, not of `a` — after `Point()` these are the same
  object, but after `Line`/`Triangle` they are not.

## Provenance

Read from ILSpy 9.0 output for `GJK`, `Simplex` and `OBB` from
`RustDedicated_Data/Managed/Rust.Global.dll` (`ilspycmd -t GJK|Simplex|OBB`). Short excerpts here
are verbatim; larger bodies are described in prose and pinned by hash to the decompiled member,
with the port's Rust (`worldgen/src/unity/gjk.rs`, `worldgen/src/unity/gjk/simplex.rs`) as the
statement of exact arithmetic. `Simplex` is a top-level `internal struct`, not nested in `GJK`.
Corrections applied against the earlier partial reading of this doc:

- `Tetrahedron()` is described in full, every test and relabel (was a placeholder).
- `Triangle()`'s a/b swap is a two-temporary sequence in the source, not a tuple deconstruction.
  Same result either way; the port uses `std::mem::swap`.
- The initial `Direction`/`ScaledDistance` come from `simplex.a`, not from a separately named
  `d0` local.
- Added the `Support` NaN/zero initial-result behaviour, the double negation in
  `GetSupportingVertex`, and the unguarded reciprocal in `DistanceInternal`.
- Field order, corner order/association, the `1E-08f` termination test and the `(s*s)/num` tail
  were all confirmed correct as previously written; no change.
