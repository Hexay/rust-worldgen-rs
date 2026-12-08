# PhysX raycast investigation log

> History, 2026-09-09..10, builds 286/287. Cut from [NATIVE-READING](../spec/NATIVE-READING.md) on 2026-12-08; the live port is `worldgen/src/unity/procobj/raycast.rs`.


Moved verbatim from the module doc of `worldgen/src/unity/procobj/raycast.rs` on 2026-10-01, when the
rejected variants, the PhysX FFI oracle and the scorer it cites were deleted (last at d23afc2).
Names in brackets (`[`score`]`, `[`Variant`]`, `cast_cooked`, ...) refer to that commit.

Ray-triangle intersection against a `MeshCollider`, as `AddToHeightMap.Apply` casts it.

```csharp
Ray ray = new Ray(origin, Vector3.down);
flag = component.Raycast(ray, out var hitInfo, bounds.size.y);
height = flag ? TerrainMeta.NormalizeY(hitInfo.point.y) : 0f;
```

### This is a hypothesis, not a transcription

Every other native routine in this port was **read** — `Matrix4x4.Inverse` and `TRS` out of
`UnityPlayer.dll` via Mono's InternalCall name table, per docs/spec/NATIVE-READING.md. **That recipe does
not reach here.** `Collider.Raycast` bottoms out in PhysX, which is statically linked into
`UnityPlayer.dll` and is not registered in the icall table, so there is no name to look up and no
index to disassemble from. Finding `Gu::intersectRayTriangle` means a signature search through
36 MB, which is a different and much worse proposition than following a name.

So this is fitted against an oracle instead — `procobj-hits.bin`, the game's own answers for
every cell of twenty real objects. The spelling below is the starting candidate, not a claim:

- **Möller-Trumbore**, the formulation PhysX uses, in f32 throughout with no widening. Native
  C++ rounds per operation; there is no Mono widening to model here (see [[mono-narrows-at-locals]]
  in the port's notes — it applies to managed code, not to this).
- **Closest hit wins**, and the BVH is not modelled at all. Traversal order changes only which
  triangle is *found first*, not which is nearest, so it cannot change the result except on an
  exact tie — and a tie needs two coplanar triangles at the same depth under one vertical ray.
- **Back faces are not hit**, matching Unity's default for a `MeshCollider` raycast.

[`score`] is what settles each of those. Do not promote any of them to a claim in prose until it
has a number attached — the Mountains residual is the cautionary tale for asserting the shape of
a native routine ahead of the measurement.

### Measured, against `traces/1000-12345-procobj` — 20 objects, 32,733 cells

Every [`Variant`] over the same cells, `worldgen procobj` 2026-09-02 (command removed in `4acc3bc` once the raycast was exact):

```text
matrix       exact 25741 (78.6393%)   near 3710   far 3282   hit-miss 0
cooked       exact 26075 (79.6597%)   near 3321   far 3337   hit-miss 0
cooked+dist  exact 24993 (76.3541%)   near 2580   far 5160   hit-miss 0
cooked+bary  exact 26082 (79.6811%)   near 3277   far 3374   hit-miss 0
```

**The pose model is the finding; the hit-point spelling is not.** Going from the captured
`worldToLocal` to a rigid `PxTransform` over a scale-baked mesh is worth **+334 cells**, and it
is the first change to beat noise. Between the two ways of turning that hit back into a world y,
`cooked+bary` is +7 cells on `cooked` — noise, the same verdict as the reciprocal below — while
`cooked+dist` **loses 1082**, so `origin + direction * t` is refuted outright and the local hit
point mapped back through the pose is right. `cooked` stays the leading candidate on the ground
that it is the simpler of the two spellings that cannot be told apart.

Note what did *not* move across any of the four: `hit-miss 0` and `far` at roughly 3300. The
residual is single-digit ulps spread over 10% of cells — `7.902586` against `7.9025936` on the
first mismatch — not a structural difference. Closing it needs PhysX's own triangle routine
rather than another rearrangement of this one, and that is a signature search through 36 MB
rather than a name lookup.

### The `localScale` capture was spent, and it is not the cause — 2026-09-09

This section used to end "the next thing worth spending is a capture, not a hypothesis:
`Transform.localScale` instead of the `lossyScale` these variants use". It was captured
(`procobj-scales.bin`, the `-ProcObj` profile) and scored as [`Variant::CookedExact`] on
`traces/1000-12345-procobj-b25`:

```text
cooked        exact 26075 (79.6597%)   near 3321   far 3337   hit-miss 0
cooked+exact  exact 26113 (79.7758%)   near 3224   far 3396   hit-miss 0
```

**+38 exact and +59 far.** Fewer non-exact cells overall, but more of them past two ulps, and an
order of magnitude less movement than the pose change's +334. That is not what a cause looks
like. It also has a mechanism against it: Unity sets `PxMeshScale` from `lossyScale`, so the
decomposition is very likely the value PhysX cooks with, and the exact scale is the wrong input
however much cleaner it reads. **`cooked` stays the leading candidate.** Unlike the Mountains
residual and the order-43 modifiers, this readback is not the fault — the family resemblance was
real and the conclusion still did not transfer.

The old wording also asserted "every captured object is an authored `0.9`". It is not: the twenty
carry `0.7575`, `0.8275`, `0.8358`, `0.9316` and others, `DecorScale` having drawn them. What is
uniform is the *shape* of the error — `localScale` is equal on all three axes and `lossyScale`
drifts per-axis by a few ulps, the drift differing per object with its rotation.

The control that makes those numbers readable: on `traces/1000-12345-procobj`, which predates the
scale dump, `cooked+exact` scores **identically to `cooked`** (26075) rather than erroring, and
all four original variants reproduce their published figures to the digit.

### Transcribed from the PhysX 4.1 source — 79.66% → 87.65%, 2026-09-09

Unity 6000.3 ships PhysX 4.1, whose source is public, so the routine did **not** need a
signature search. Every variant above was a rearrangement of a Möller-Trumbore *guess*; PhysX's
actual scaled-mesh path is a different space, and reading it moved more than every fitted
hypothesis put together. See [`cast_skew`] and [`triangle_physx`].

```text
                   size 1000 (20 objects, 32733 cells)   size 4500 (30 objects, 36809 cells)
matrix                78.6393%                              83.5747%
cooked                79.6597%                              83.6181%
skew                  87.6516%                              88.7038%   <- leading
skew+unity            78.6821%                              83.8056%
skew+exact            81.0558%                              85.0336%
skew+fma              86.8023%                              -
```

**It is not bit-exact.** What the numbers buy is a much narrower question, because each of these
is a hypothesis killed with a measurement rather than an argument:

- **The composition is PhysX's, not Unity's.** `skew+unity` swaps the composed
  `scale.getInverse() * pose.getInverse()` for Unity's captured `worldToLocalMatrix` — the same
  map computed differently — and loses 2936 cells. PhysX builds its own.
- **`PxMat33(PxQuat)` is worth 2616 cells on its own.** Building the rotation by rotating three
  basis vectors instead cost more than every other difference combined. At size 4500 a world
  coordinate reaches 2250 where an ulp is 2.4e-4, and the transform cancels two of them.
- **`lossyScale` is what PhysX cooks with**, twice over: `skew+exact` loses 2159 cells. This is
  the reverse of the Mountains residual and of the order-43 modifiers, where the exact input
  won — the family resemblance did not transfer, and now it has a number against it in both
  formulations.
- **The cast origins are not the problem.** `procobj-origins.bin` records the world-space origin
  the game cast from; scoring against it is **bit-identical** to recomputing
  `DenormalizeX(Coordinate(j))`, so that transcription is exact.
- **FMA contraction is not it**, at least in the triangle test: `skew+fma` loses 278.
- **The residual is not tie-breaking.** Of 4042 remaining misses, **21** land within 1e-3 of a
  triangle edge; 4021 are interior. So the midphase's visit order does not decide them, and the
  cooked RTree — which no capture holds and which was the feared blocker — is **not** needed.

What is left is sub-ulp arithmetic on interior cells, with every expression in the chain now
read from the source rather than guessed. That makes the next step the shipped binary rather
than more spellings: the algorithm question is closed and only the codegen question is open.
Do not add another fitted variant without a source or a disassembly behind it.

### Decomposed against PhysX's own answers — and two structural questions are closed

`procobj-bary.bin` records `RaycastHit.triangleIndex`, `barycentricCoordinate`, `normal` and the
full `point`, so the residual can be split rather than scored end to end. Over the 8498 cells
where both sides hit, on `traces/1000-12345-procobj-n`:

```text
different triangle chosen                0 (0.00%)
source triangle off PhysX's plane        0 (0.00%)   worst cos 0.999999762
same triangle, u/v differ             3903 (45.93%)
```

- **Selection is exact.** Never once does the port choose a different triangle from PhysX. The
  transform is right to well inside a triangle, and the midphase's visit order is irrelevant —
  which is the second, independent confirmation that the cooked RTree is not needed.
- **The cooked mesh is the dumped mesh.** Every source triangle lies in the plane PhysX reports.
  Unity's cooking (mesh cleaning, colocated-vertex welding) did not move a vertex anywhere in
  this corpus, so `sharedMesh.vertices` is the geometry PhysX raycasts.

### `operator/=` is a reciprocal, and it was worth 498 u/v cells — 2026-09-09

`PxVec3::normalize` is `if(m > 0.0f) *this /= m`, and `PxVec3::operator/=` is
`f = 1.0f/f; x *= f; y *= f; z *= f` — **one reciprocal then three multiplies**, not three
divides. Spelling it as divides put the local direction an ulp out, and that direction feeds
`pvec`, `det` and `v` in every triangle test, so it was not local to a cell: fixing it took
`skew` to **87.8257%** and dropped the u/v disagreements from 3903 to **3405**.

Worth generalising: every remaining question here is of this kind. The algorithm is settled and
what is left is which *spelling* of an operator the source uses. `1.0f/x` then multiply, and
`x/y`, are different functions.

**f64 is worse, which is the useful direction.** `skew+f64` carries the triangle test in double
and scores 86.5518% against f32's 87.8257%. The port is therefore *closer to the game than the
exact real answer is* — we are already approximating PhysX's own rounding rather than suffering
a precision deficit, and no amount of added precision will help.

### The routine is located in the binary, and the binary is fast-math — 2026-09-09

It never needed a signature *search* either. The culling epsilon `2**-46` is `0x28800000`, which
appears 35 times in `UnityPlayer.dll`'s `.rdata`; mapping the PE sections and scanning `.text`
for RIP-relative displacements resolving to those addresses gives 35 code sites, and objdump
reads them. Around twenty are scalar inlinings of `Gu::intersectRayTriangle`; one
(`0x181aed47c`, 35 packed ops) is the BV4 SIMD variant. `scripts/native/refsites.py` is the recipe:
a constant in `.rdata` locates code only after you resolve the references to it.

At `0x181ac68eb` the culled branch is unmistakable — two `comiss` against `det` for the `u` and
`u+v` bounds, the cross and dot products between them, and then:

```text
addss  xmm2,xmm10
addss  xmm2,xmm6        ; t = edge2.dot(qvec), left-associated
divss  xmm2,xmm8        ; t / det
```

**A divide, where the source says `inv_det = 1.0f/det; at = t*inv_det`.** Folding
`t * (1.0f/det)` into `t/det` is not a `/fp:precise` transform, so this build is fast-math and
the emitted arithmetic is not the written arithmetic. Transcribing the source is therefore not
automatically right, which is worth knowing before the next spelling question.

**`enlarge` is 1e-4, not zero.** The bounds are emitted as `det*c1` / `det*c2`, and reading the
pool at `0x181f4b65c`/`0x181f4afb0` gives `c1 = -9.999999747e-05` and `c2 = 1.000100017`. So
`mGeomEpsilon` is `1e-4` in the shipped mesh — `MeshDataBase` only *defaults* it to 0, and the
cooking assignment that sets it could not be found in the published source. `scripts/native/refsites.py`
plus `readconst.py` reads any such constant by virtual address. It changes only which triangles
are *accepted*, not the `u`/`v` of an accepted one, which is consistent with selection already
being exact.

[`Variant::SkewBinary`] applies that enlarge together with a `(z*c + x*a) + y*b` dot association
read from the same site, and scores **87.5783%** — below `skew`. The two changes are confounded
in one variant and the register-to-component mapping behind the association is the less certain
half, so that number rules out the pair as spelled and settles neither on its own.

The divide is still not the change to make: [`Variant::SkewDivided`] scores **87.3950%** against
`skew`'s 87.8257%. The explanation is in the same disassembly — that copy never scales `u` and
`v`, so its caller discarded them and the compiler was free to fold. The mesh raycast needs both
(they become `RaycastHit.barycentricCoordinate`), so its inlining keeps the single reciprocal,
which is what the port already does. Identifying *that* copy specifically, and reading the
association of each dot and cross out of it, is the remaining work.

### Three finite spaces, each exhausted — the current spelling is optimal in all of them

Summing three products has exactly **three** associations that differ in floating point;
commuting within a pair changes nothing. Rotating a triangle's vertices has exactly three
orders. So these are enumerations, not searches, and each is now measured to the end:

```text
                    (x+y)+z      (z+x)+y      (y+z)+x
dot association     87.8257%     87.5783%     87.5966%
matrix association  87.8257%     86.9826%     87.0467%

                    (0,1,2)      (1,2,0)      (2,0,1)
vertex order        87.8257%     86.2096%     85.9072%
```

**The plain, source-faithful spelling wins every one.** Two consequences worth stating:

- The disassembly's reassociated dot at `0x181ac69a3` is real but belongs to a *different*
  inlined copy — the one that discards `u`/`v`. Reading a spelling off the wrong inlining and
  applying it here costs cells. Match the call site, not just the routine.
- Cooking does not rotate the vertex order, which the normal test could not have shown (a
  rotation preserves the plane exactly) and which selection could not have shown either.

With `enlarge` immaterial (−2 cells) and FMA, f64, the exact scale and Unity's matrix all worse,
**every dimension that can be enumerated has been, and the port sits at the optimum of all of
them at 87.8257%.** The residual is therefore not an association, not a rotation, and not a
precision question. What is left is outside the modelled chain — most plausibly that the cooked
vertices differ from `sharedMesh.vertices` in their last bits, which the plane test cannot rule
out (its worst agreement was cos 0.999999762, not 1.0) and which no managed API exposes.

### The plane-offset test cannot answer the vertex question — the control says so

With the associations exhausted, the live hypothesis was that the cooked vertices differ from
`sharedMesh.vertices` in their last bits. [`plane_offset`] maps PhysX's exact `hit.point` back
into vertex space and measures it against the plane through our three vertices, which looked
decisive: **mean `+8.970e-6` against a mean absolute of `9.054e-6`** — one-sided, not noise about
zero, exactly what intersecting different geometry would produce.

**It is an artefact, and only the control shows it.** Running our *own* reconstruction — a point
that is on that plane by construction — through the same inverse mapping gives mean `+1.128e-5`,
same order and same sign. The round trip through an f32 world-space point at magnitude ~500 loses
more than the effect being looked for. PhysX's points are, if anything, *closer* to our plane
than our own are.

**Split by distance from the origin, it refutes the vertex hypothesis outright.** The round
trip's error scales with `|position|`, so the near-origin objects are where the instrument can
actually see:

```text
obj 16  |xz| 44.3   theirs 1.743e-6   control 6.825e-6
obj  7  |xz| 73.5   theirs 1.768e-6   control 1.177e-5
obj  5  |xz| 78.4   theirs 2.133e-6   control 2.181e-6
obj 15  |xz| 80.7   theirs 6.654e-6   control 6.631e-6
obj 17  |xz| 87.6   theirs 3.329e-6   control 6.701e-6
obj 11  |xz| 95.9   theirs 2.749e-6   control 9.469e-6
```

PhysX's points sit on our planes **at least as well as our own reconstructions do**, never worse
and often several times better. Intersecting different vertices would put them *further* off, so
the cooked mesh is the dumped mesh — a second, independent confirmation of the normal test, and
the end of the last standing hypothesis.

Both the aggregate and its control are kept. Without the control the aggregate reads as proof of
a finding that is not there; see [[self-validating-oracles]].

### `RaycastHit.point` really is the barycentric position — 75.03% says so

The one measurement nothing else explained: feeding PhysX's own `u`/`v` through the
reconstruction fails on 46% of cells. Two readings fit. Either the barycentrics are a lossy
readback, or `point` is not the barycentric position at all — `PxHitFlag::ePOSITION` is opt-in,
and a caller that does not ask gets `origin + dir*distance` filled in by Unity instead, which
would make `u`/`v` a by-product that never touches the reported point.

[`Arith::Distance`] models the second: the skew pipeline's `t`, scaled back by `mDistCoeff`,
applied along the world ray. It scores **75.0313%** against `skew`'s 87.8257% — the worst of any
variant here. So the position is built barycentrically, the first reading is the right one, and
`barycentricCoordinate` is the lossy value. Both halves of that question are now measured rather
than assumed.

**`RaycastHit.barycentricCoordinate` is NOT PhysX's `u`/`v`, and this measured it.** Feeding
"their" u/v back through the reconstruction should reproduce their `point.y` exactly — the
reconstruction is confirmed, since it does exactly that wherever our own u/v agrees. It fails on
3881 cells, and no cyclic rotation of the triple fixes any of them. A value that cannot rebuild
the point it came from is a lossy readback, not the solver's state. So this field cannot serve
as a u/v oracle; the triangle index and the normal, which are exact, can. Same shape as
[`crate::procobj::Object::position`]'s warning and as `landmarks.json`'s rotations — the dump
records a decomposition of the answer, not the argument.

**`hit-miss 0` is the result, not the 78%.** Every structural question listed above is settled by
that one bucket: the cull rule, the winding, the epsilon, closest-hit selection, the world/local
matrix direction, and the world-vs-local `max_distance` question below all decide *whether* a
cell is hit, and across 32,733 cells the port and the game never disagree about that. The
geometry is right and only the arithmetic differs — 90% of cells are already within two ulps.

Hypotheses tested and rejected, each by rescoring rather than by argument:

- `t = dot(e2, q) * (1.0 / det)` instead of `/ det`: +4 cells in 32,733. Noise.

~~**The most likely remaining cause is that PhysX does not do it this way at all.**~~ Tried, and
it is worth +334 cells — see [`cast_cooked`] and the table above. It did not close the gap.

**Caveat on the corpus.** These 20 objects are `Add_To_Height` decor rocks at size 1000. The
6,907 road and rail meshes at 4500 — the ones the stage exists for — are NOT represented here:
the `Hierarchy >= 2` gate leaves no road meshes at this size. They are also the identity-transform
case, so they exercise strictly less of the above; a good score here does not transfer
automatically, but a bad one there would be a new finding rather than a repeat.

### The raycast is exact on every object; the last one has the wrong pose — 2026-09-10

After the BV4 fix, 19 of the 20 objects at 1000-12345 are bit-exact on **both** targets — all
8098 of their cells reproduce PhysX's `u` and `v` and its `point.y`, every bit. The whole
remaining residual is object 15, which misses on all 400 of its cells and none of the others.

It is not the mesh. Object 11 has the byte-identical mesh (`mesh_digest` matches; 520 verts, 671
tris) under a different pose and is 348/348 exact — so the same triangles, the same code and the
same arithmetic give a perfect score and a total failure, and only the transform differs.

It is the pose, and the hierarchy says which one:

```text
           leaf Transform     chain-unity     (u/v exact / y exact)
  obj 11      348/348             0/77
  obj 15        0/57            400/400
  all         8098/8155        3264/1859
```

`compose_chain` walking the captured ancestor chain reproduces **every one of object 15's 800
barycentrics and all 400 reconstructed heights**, and it was never fitted to them. On the other
nineteen it scores zero, and the leaf `Transform` is perfect. So the two readbacks are different
roundings of one pose, they agree on nineteen objects, and on object 15 the leaf one is not what
Unity handed PhysX.

That makes the remaining 4.32% a **capture** result, not a port one — the same class as
`Object::position`'s warning and `landmarks.json`'s rotations. In generation the port composes
the pose itself and never reads a leaf readback, so nothing here is a spelling to change: do not
"fix" it by preferring the chain, which would break nineteen objects to repair one.

A ±2 ulp coordinate descent over the ten pose floats finds **0 of 400** on the u/v target and
climbs to 84% held out on the `y` target — `u`/`v` are all-or-nothing, so a greedy search sits on
a plateau, while `y` has a gradient and will happily converge on a pose that is merely nearby.
The gradient target found a plausible wrong answer; the strict target found nothing; the
principled candidate found the exact one. Rank the evidence that way round.
