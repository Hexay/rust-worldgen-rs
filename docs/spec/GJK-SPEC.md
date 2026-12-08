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
to each other and to the managed code. So the C# below can be ported directly, in true f32 —
this is the Burst regime, not the Mono one.

## OBB

Field order is also the native layout: `rotation`(0x00) `position`(0x10) `extents`(0x1C)
`forward`(0x28) `right`(0x34) `up`(0x40) `reject`(0x4C). GJK reads only `position`, `extents`,
`forward`, `right`, `up` — `rotation` and `reject` are never touched.

<!-- spec: Rust.Global/OBB -->
```csharp
public OBB(Vector3 position, Vector3 scale, Quaternion rotation, Bounds bounds)
{
    this.rotation = rotation;
    this.position = position + rotation * Vector3.Scale(scale, bounds.center);
    extents = Vector3.Scale(scale, bounds.extents);
    forward = rotation * Vector3.forward;
    right   = rotation * Vector3.right;
    up      = rotation * Vector3.up;
    reject  = extents.sqrMagnitude;
}

public float SqrDistance(OBB other)
{
    return GJK.Distance2(in this, in other);
}
```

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

<!-- spec: Rust.Global/Simplex -->
```csharp
private void Point()
{
    Direction = a;
    ScaledDistance = Vector3.SqrMagnitude(Direction);
}

private void Line()
{
    Vector3 vector = b - a;
    float num = Vector3.Dot(vector, vector);
    if (Vector3.Dot(-a, vector) >= num) { size = 1; a = b; Point(); }
    else
    {
        Direction = Vector3.Cross(Vector3.Cross(vector, a), vector);
        ScaledDistance = Vector3.Dot(Direction, a);
    }
}

private void Triangle()
{
    Vector3 rhs = a - c;
    Vector3 lhs = b - c;
    Vector3 vector = Vector3.Cross(lhs, rhs);
    Vector3 lhs2 = Vector3.Cross(lhs, vector);
    Vector3 lhs3 = Vector3.Cross(vector, rhs);
    float num = Vector3.Dot(lhs2, b);
    float num2 = Vector3.Dot(lhs3, c);
    if (num < 0f)
    {
        if (num2 >= 0f || Det(vector, lhs2, c) < 0f)
        {
            a = b;
        }
    }
    else if (num2 >= 0f)
    {
        float num3 = Vector3.Dot(c, vector);
        if (num3 < 0f)
        {
            Vector3 vector2 = b;
            Vector3 vector3 = a;
            a = vector2;
            b = vector3;
            vector = -vector;
            num3 = 0f - num3;
        }
        Direction = vector;
        ScaledDistance = num3;
        return;
    }
    b = c;
    size = 2;
    Line();
}
```

`Det(a, b, c) = Dot(Cross(a, b), c)`:

<!-- spec: Rust.Global/Simplex -->
```csharp
private static float Det(Vector3 a, Vector3 b, Vector3 c)
{
    return Vector3.Dot(Vector3.Cross(a, b), c);
}
```

### `Tetrahedron()` — highest-risk region

Verbatim. Every named `bool` below is a `>= 0f` (or `>= -1E-05f`) test on a raw dot/determinant of
unnormalised f32 quantities, so **a one-ulp difference in any of them flips a branch** and changes
which face survives into `Triangle()`. Nineteen sign tests total in the worst case: 3 for the
enclosure test, 3 more `Dot(*, d) >= 0f` (`flag`..`flag3`), 6 `Det(...) >= 0f`
(`flag4`..`flag9`), and 3 further `Dot(*, d) >= 0f` (`flag12`..`flag14`) on the else path.

<!-- spec: Rust.Global/Simplex -->
```csharp
private void Tetrahedron()
{
    Vector3 lhs = Vector3.Cross(a, b);
    Vector3 lhs2 = Vector3.Cross(b, c);
    Vector3 lhs3 = Vector3.Cross(c, a);
    Vector3 vector = new Vector3(Vector3.Dot(lhs, d), Vector3.Dot(lhs2, d), Vector3.Dot(lhs3, d));
    if (vector.x >= -1E-05f && vector.y >= -1E-05f && vector.z >= -1E-05f)
    {
        Direction = Vector3.zero;
        return;
    }
    bool flag = Vector3.Dot(lhs, d) >= 0f;
    bool flag2 = Vector3.Dot(lhs2, d) >= 0f;
    bool flag3 = Vector3.Dot(lhs3, d) >= 0f;
    Vector3 vector2 = d - a;
    Vector3 vector3 = d - b;
    Vector3 vector4 = d - c;
    Vector3 vector5 = Vector3.Cross(vector2, vector3);
    Vector3 vector6 = Vector3.Cross(vector3, vector4);
    Vector3 vector7 = Vector3.Cross(vector4, vector2);
    bool flag4 = Det(vector5, vector2, d) >= 0f;
    bool flag5 = Det(vector6, vector3, d) >= 0f;
    bool flag6 = Det(vector7, vector4, d) >= 0f;
    bool flag7 = Det(vector3, vector5, d) >= 0f;
    bool flag8 = Det(vector4, vector6, d) >= 0f;
    bool flag9 = Det(vector2, vector7, d) >= 0f;
    bool num = flag4 && flag7 && !flag;
    bool flag10 = flag5 && flag8 && !flag2;
    bool flag11 = flag6 && flag9 && !flag3;
    if (num || flag10 || flag11)
    {
        if (flag10)
        {
            a = b;
            b = c;
        }
        else if (flag11)
        {
            b = c;
        }
    }
    else
    {
        bool flag12 = Vector3.Dot(vector2, d) >= 0f;
        bool flag13 = Vector3.Dot(vector3, d) >= 0f;
        bool flag14 = Vector3.Dot(vector4, d) >= 0f;
        bool num2 = !flag4 && !flag9 && flag12;
        bool flag15 = !flag5 && !flag7 && flag13;
        bool flag16 = !flag6 && !flag8 && flag14;
        if (num2 || flag15 || flag16)
        {
            a = b;
            b = c;
        }
    }
    c = d;
    size = 3;
    Triangle();
}
```

Things that look like bugs and must be ported anyway:

- `flag`/`flag2`/`flag3` **recompute** `Dot(lhs, d)` etc., which are exactly `vector.x/y/z`. Same
  values, no rounding difference — but keep the recomputation if you mirror the native code's
  instruction sequence; it is free to fold.
- On the else path all three of `num2`, `flag15`, `flag16` take the *same* action (`a = b; b = c`).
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

Bodies here are verbatim ILSpy 9.0 output for `GJK`, `Simplex` and `OBB` from
`RustDedicated_Data/Managed/Rust.Global.dll` (`ilspycmd -t GJK|Simplex|OBB`). `Simplex` is a
top-level `internal struct`, not nested in `GJK`. Corrections applied against the earlier
partial reading of this doc:

- `Tetrahedron()` is now the full verbatim body (was a prose placeholder).
- `Triangle()`'s a/b swap is a two-temporary sequence in the source, not a tuple deconstruction;
  the doc's `(a, b) = (b, a)` shorthand was rewritten to the emitted form.
- The initial `Direction`/`ScaledDistance` come from `simplex.a`, not from a separately named
  `d0` local.
- Added the `Support` NaN/zero initial-result behaviour, the double negation in
  `GetSupportingVertex`, and the unguarded reciprocal in `DistanceInternal`.
- Field order, corner order/association, the `1E-08f` termination test and the `(s*s)/num` tail
  were all confirmed correct as previously written; no change.
