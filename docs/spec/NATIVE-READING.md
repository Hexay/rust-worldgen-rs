# Reading native Unity code instead of guessing it

`Vector3.Slerp` is `[FreeFunction]` — an InternalCall with no IL. We spent a long search scoring
8192 candidate models against an oracle. That was the wrong tool: **the machine code is on disk**,
and Mono's internal-call table names every one of these functions.

This document is the recipe, and the transcription it produced.

## Recipe: name -> address -> disassembly

Mono resolves `[MethodImpl(InternalCall)]` by name at runtime, so `UnityPlayer.dll` must contain
both the name strings and the function pointers. In build 286 they are two parallel arrays in
`.rdata`:

| array | file offset | entries |
|---|--:|--:|
| `const char* names[]` | `0x1cd4590` | 3972 |
| `void* funcs[]` | `0x1ccc970` | 3972 |

1. `strings -t x UnityPlayer.dll | grep Internal_Slerp` -> string at file `0x1cb25c8`.
2. Convert to a VA with the section table (`objdump -h`): `.rdata` is file `0x1c11400` -> VA
   `0x181c12000`, so the string is VA `0x181cb31c8`.
3. Scan the file for that VA as a little-endian qword -> found at file `0x1cd9050`, i.e. index
   `(0x1cd9050 - 0x1cd4590) / 8` = **2392** of the name array.
4. Find the function array: the longest run of `.text`-range qwords in `.rdata` with exactly the
   same length (3972). `funcs[2392]` = VA `0x1800b68b0`.
5. `objdump -d --start-address=... -M intel UnityPlayer.dll`.

Step 4 generalises: any run of N `.text` pointers matching the name-array length is the pointer
array. Neighbours cross-check — index 2391 is `Matrix4x4::Internal_CompareApproximately` and 2393
is `Vector3::Internal_SlerpUnclamped_Injected`, exactly as the name array orders them.

Steps 1-4 are still done by hand — there is no `worldgen icall`. Nothing here needs the game to run.

## Ground truth: `Vector3::Slerp`

`Internal_Slerp_Injected` (`0x1800b68b0`) is a thunk: `t = min(max(t,0),1)` then tail-calls the
real body at `0x18056cca0`. Constants: `kEpsilon = 1e-5` (`0x3727c5ac`), parallel threshold
`0x3f7fff58` = `0.9999899864` (the float below `1 - 1e-5`, not `1 - 1e-5` recomputed), and
`PI = 0x40490fdb`.

```
fromMag = sqrt((a.x*a.x + a.y*a.y) + a.z*a.z)      // x first
toMag   = sqrt((b.x*b.x + b.y*b.y) + b.z*b.z)
if (fromMag < 1e-5 || toMag < 1e-5) -> degenerate lerp

dot = ((a.y*b.y + a.x*b.x) + a.z*b.z) / (toMag * fromMag)   // y first, and |b|*|a|
magT = ((1-t) * fromMag) + (t * toMag)

if (dot > 0.9999899864)                            // near-parallel
    out.i = (t * b.i) + ((1-t) * a.i)              // and returns; magT unused

u = a / fromMag                                    // divide, componentwise
if (dot < -0.9999899864)                           // opposite
    axis  = OrthoNormalVectorFast(u)
    angle = t * PI
else
    c     = Cross(a, b)                            // UNNORMALISED a and b
    axis  = c / sqrt((c.y*c.y + c.x*c.x) + c.z*c.z)   // y first again
    angle = acosf(dot) * t

M = AxisAngleToMatrix(axis, angle)                 // Rodrigues, via sinf/cosf, with a (1-cos) term
out.x = ((M[1]*u.y + M[0]*u.x) + M[2]*u.z) * magT  // y term added first, then x, then z
out.y = ((M[4]*u.y + M[3]*u.x) + M[5]*u.z) * magT
out.z = ((M[7]*u.y + M[6]*u.x) + M[8]*u.z) * magT
```

`OrthoNormalVectorFast` (`0x18056c600`) is the usual one — `|n.z| > 0.7071068` picks
`(0, -n.z, n.y)`, else `(-n.y, n.x, 0)` — but note it scales by a **reciprocal** (`1.0f/mag` then
multiply), where Slerp itself **divides**. Two different codings of "normalise" in adjacent
functions; only measurement or disassembly would ever tell you.

### What the model search got right, and what it could not have found

Confirmed by the disassembly: `weighted_lerp` / `weighted_mag` (`b*t + a*(1-t)`), `perp_cross`
(the axis comes from `Cross(a,b)`, not from projecting `u` out of `to`), normalising by division
rather than reciprocal, `cos` of the whole angle rather than the half-angle, and f32 throughout.

Missed, and they are exactly the residual that held `general` at 30%:

- **`dot` sums the y term first.** `(a.y*b.y + a.x*b.x) + a.z*b.z`. The cross-product magnitude
  does the same. No one guesses this; the search space of add orders is large and unmotivated.
- **The rotation is a real 3x3 matrix**, built by `AxisAngleToMatrix` with its `1-cos` terms, then
  applied with its own add order. Algebraically the basis form, numerically not.
- **The denominator is `toMag * fromMag`**, in that order.

The lesson is the point: a model search can only confirm or reject hypotheses someone thought of.
Reading the code has no such ceiling. For any native function, disassemble first and use the oracle
to *verify* the transcription rather than to *search* for it.

## Result

Scored against the same designed inputs the search used, with no new game run:

| group | search | transcription |
|---|--:|--:|
| planar | 99.830% | 99.830% |
| skew | 99.787% | 99.845% |
| narrow | 99.998% | 99.998% |
| **general** | **30.265%** | **99.955%** |

`general` is the group real callers land in. The remaining 0.05% was entirely `acosf`: a four-ulp
displacement of it turned every surviving miss into an exact match, in every group. The player
statically linked its own copy (`0x181bd0c40`), a few ulps from this process's UCRT — calling the
UCRT directly scored identically to Rust's intrinsic, so there was no third implementation lying
around to borrow.

## `acosf` (`0x181bd0c40`), and the result

Transcribed in `worldgen/src/math/crt.rs`. fdlibm's *shape* with coefficients that are not fdlibm's,
and a deliberate mix of precisions that only the disassembly settles:

| branch | reduction | finishes in |
|---|---|---|
| `\|x\| < 2^-26` | — | returns `pi/2` |
| `\|x\| < 0.5` | `z = x*x` | f64 — `pi/2 - (x - (tail - x*R))`, with `x*R` rounded to f32 first |
| `x <= -0.5` | `z = (1-\|x\|)/2`, `s = sqrt(z)` | f64 — `pi - 2*((s*R - tail) + s)` |
| `x >= 0.5` | same | **f32 throughout**, via `head = s` with its low 16 mantissa bits cleared |

`R(z)` is degree 4 over degree 1, evaluated as `((((P4 - z*P3)*z - P2)*z + P1)*z) / (Q1 - z*Q0)`.

With it in place, `Vector3.Slerp` is **exact**: 240,000/240,000 on the designed groups and
200,000/200,000 on triples recorded from real terrain, across every branch. Two independent input
sets, no misses.

Reading is one step of a larger loop — docs/guides/BIT-EXACT-METHOD.md has the rest, including the blame table
that named `acosf` here and `NormalizeX` in `GetNormal` immediately afterwards.

## `Quaternion::EulerToQuaternion` — the libm regime

Read next, and it produced a **fourth** precision regime rather than a fourth transcription. The
body is the ordinary half-angle product, but it is C++:

```cpp
float cX(cos(someEulerAngles.x / 2.0f));   // overload resolution -> cosf
```

`cosf` is not correctly rounded, where `Mathf.Cos` is `(float)Math.Cos((double)f)`, which is. So a
port that models this the way it models every other `Mathf` call is 1 ulp out — measured at 4 of 6
components across three recorded rotations. In Rust that means `f32::sin`, not
`(x as f64).sin() as f32`, and it couples the port to the host libm: `windows-msvc` routes both to
the same UCRT entry point, which is why this works and why it is not guaranteed to on another
target. Unlike `acosf`, the player's copy has **not** been transcribed — orders 13-19 passing is
evidence the host libm agrees on those inputs, not proof it agrees everywhere.

The consequence for the port is in PLACEMENT-SPEC §0; the rule it generalises to is in
BIT-EXACT-METHOD's narrowing section. Note the trap it hides behind: LLVM constant-folds
`f32::sin` of a literal in **double** precision, so a fixture with a constant angle measures the
optimiser instead of libm and fails against a correct port. `black_box` the input.

## `Quaternion::LookRotation` — icall 2407, and the regime boundary inside one call

`UnityEngine.Quaternion::Internal_LookRotation_Injected`, name string at file `0x1cb2948`, name
array index **2407**, function VA **`0x1800b7020`**. Neighbours cross-check: 2406 is
`Internal_AngleAxis_Injected`, 2408 is `Mathf::GammaToLinearSpace`.

The wrapper is thin. Two functions do the work:

| function | VA | what |
|---|---|---|
| `LookRotationToMatrix` | `0x180582ec0` | orthonormal basis `[right \| up \| forward]`, returns false on failure |
| `MatrixToQuaternion` | `0x180586510` | Shepperd's method with `nxt = [1, 2, 0]`, then a divide-normalise |

Constants, read out of `.rdata`: degenerate-axis epsilon `1e-5` (`0x181f3e4f0`), orthonormality
tolerance `1e-6` (`0x181f3e4cc`), and `0.5` (`0x181f3e6c0`).

Three details that a from-memory implementation gets wrong:

- It **divides** each component by the magnitude — `divss`, not a reciprocal multiply.
- Lengths associate as `(x*x + y*y) + z*z`, and the final quaternion normalise as `((x²+y²)+z²)+w²`.
- The basis is rejected when `|up x forward|²` is more than `1e-6` from 1, *after* both length tests
  pass. On failure the native code retries via `0x180582a70` with world up before giving up on
  identity — that retry is still unread, because nothing in the corpus reaches it.

**The regime boundary runs through the middle of one expression.** `DecorAlign` builds its arguments
with `Vector3.Cross` and `Vector3.Lerp`, which are *managed* — each component is one expression
stored into a float field, so it evaluates in f64 and narrows once. It then hands them to
`LookRotation`, which is *native* and true f32. Writing the managed pair in f32 costs exactly one ulp
on the rotation, and that ulp is what the order-35 score stream showed: 4.8% matched with every miss
one ulp out, going to a clean structural boundary once they were widened. See [[bit-exact-method]].

## `Quaternion::eulerAngles` — icall 2404, read

`Quaternion.eulerAngles` is managed glue over one icall:

```csharp
get { return Internal_MakePositive(Internal_ToEulerRad(in this) * 57.29578f); }
```

`Internal_MakePositive` is managed and transcribes directly. `Internal_ToEulerRad` is
`QuaternionScripting::ToEuler`.

### Read the right binary

**Three `UnityPlayer.dll` exist on this machine and they are three different builds.** The port
targets the dedicated server, so use the one under `steamcmd/steamapps/common/rust_dedicated`. An
earlier version of this section recorded addresses taken from the *client* install by mistake; the
icall **index** was the same and every address was wrong, which is the worst shape a mistake here
can take — it looks verified.

| | client install | **dedicated server (use this)** |
|---|--:|--:|
| size | 36,395,008 | 36,354,048 |
| `.rdata` file -> VA | `0x1c1f800` -> `0x181c21000` | `0x1c11400` -> `0x181c12000` |
| name array | `0x1ce2990` | `0x1cd4590` |
| func array | `0x1cdad70` | `0x1ccc970` |
| entries | 3972 | 3972 |
| `funcs[2404]` | `0x1800b6900` | **`0x1800b6e00`** |

The server figures match what this document's build-286 sections already record, which is the
cross-check that caught it. The `rustserver` copy is a third, older build.

**Since 2026-09-03 the steamcmd copy is a fourth: 36,409,344 bytes, updated in place.** Every address
in this document is for 36,354,048, which now lives only at `C:\rust-builds\287-24253458\`. Read that
one — it is the build every trace was captured against, so it is also the build any measurement here
is scored against. Check the size before the first `objdump`; the addresses will resolve to *some*
instruction either way, which is again the shape of mistake that looks verified.

### The function

`Internal_ToEulerRad_Injected` is name index **2404**, cross-checked by neighbours 2403
`Internal_FromEulerRad_Injected` and 2405 `Internal_ToAxisAngleRad`. The thunk at `0x1800b6e00`
makes two calls: `NormalizeSafe` at `0x1800575b0` — `((x*x + y*y) + z*z) + w*w`, `sqrtss`, and the
identity quaternion below `0x3727c5ac` (1e-5) — then `0x180586080` with `order = 4`, Unity's
default ZXY.

**`0x180586080` never reads `order`.** It is the ZXY specialisation; the other five orders live in
code this has not read, and nothing here describes them. Two `lea`/`cmp` pairs on `rsi`/`rdi`
compare address constants that can never be equal — a devirtualised template's dead
compare-against-sentinel — so the branches they guard are unreachable.

```text
sin_x = (z*y) - (x*w)
singular when |sin_x| >= 0.4999989867210388          ; 0x3effffde, a hair under a half
x = -asinf(clamp(sin_x + sin_x, -1, 1))              ; the -1.0 scale and the clamp are 0x180586030
y =  atan2f(2*((w*y) + (x*z)), (((z*z) - (x*x)) - (y*y)) + (w*w))
z =  atan2f(2*((w*z) + (x*y)), (((y*y) - (z*z)) - (x*x)) + (w*w))

; gimbal lock: roll is zero, yaw comes from the sum/difference products
a = z*y + x*w   b = w*z + x*y   c = x*y - w*z   d = x*w - z*y
y = atan2f(c*d + a*b, a*d - c*b)   z = 0
```

The association above is the one the disassembly emits, and it matters: every term is a `float`
local. Output order is `unpcklps xmm8, xmm6` then `movsd [rbx]` and `movss [rbx+8], xmm9`, so `x` is
the `asinf` term, `y` the first `atan2f`, `z` the second. `atan2f` is `0x180586070`, a `jmp` to the
CRT at `0x181bd1084`; `asinf` is `0x181bd0a54`.

### What the closed form cost, and what reading it bought

Before reading it the yaw term was *fitted*: five candidate spellings scored against recorded
eulers, and `atan2(2wy, w^2 - y^2)` won 42/42 on one stage's 42 samples. On 808 samples from
another stage the same spelling scored **799/808**, the misses needing radians −42 to +16 ulp away —
a spread across decades, so not a rounding tie. Modelling `NormalizeSafe` changed none of them;
those quaternions are already unit to the bit.

Reading the function explains both results. The fitted spelling is exactly what the ZXY arm
collapses to at `x = z = 0`, so it had the algebra right and could never have covered a non-yaw
rotation at all. Transcribed in full it closed **405 of 414 rotation mismatches across six
stages**: River Objects went from 8 refused to 663 spawns bit-exact, and Road Objects from 397
wrong rotations to none.

**The 9 that remain are the same 9 the closed form missed**, on Telephone Poles. They were assumed
to be the transcendentals. They are not — see the next section.

## What the 9 actually were, and why neither transcendental was the cause

Not a transcendental at all. They are `march::shoulder`: `SpawnSide` walks a candidate out to the
verge with `vector4.x += vector3.x * num9`, one expression stored into a `float` field, which Mono
evaluates wide and narrows once. Spelled in f32 the product rounds first, and 14 of 808 candidates
at order 96 land ±1 ulp out in x or z. `SpawnObjectsNeighborAligned` then turns each pole to face
from its previous banked candidate to its next, so one wrong candidate turns both its neighbours —
and at the end of a run, where `next` clamps to the candidate itself, its own rotation too. Checked
at every index: each of the 9 rotation misses reads a neighbour from the 14, and none misses without
one. Fixed in `lane-objects` (5d73966); both road-object rows then go exact.

The blame table said so before the fix landed. The angular error on the worst pole was ~5e-6 rad,
where one f32 ulp of `atan2f` at that magnitude is ~1e-7 — **two decades too large to be rounding in
the last operation**. That size check is the cheap step this skipped for a while, and BIT-EXACT-
METHOD already prescribes it: size the residual before naming a cause.

### `atan2f` (`0x181bd1084`; `0x181bdc544` in 289) — ported (2026-10-02)

Its first two instructions are `cvtss2sd`: it promotes both arguments, runs a 241-entry table kernel
(`table[j] ≈ atan((j+16)/256)`, `0x181c900e0` in 289; reduction `t = (256y - kx)/(ky + 256x)` with
`k = trunc(256r + 0.5)`, then `(t + table) - t³·C`) in double, and returns through `cvtsd2ss`.
Below `r = 1/16` it is a polynomial `r - (C2 - (A - r²B)r²)·r³`. The 287 and 289 bodies are
instruction-identical.

The earlier reading called this identical to `(y as f64).atan2(x as f64) as f32`. It is not: `C` is
`0x3fd5555555550877`, not a third, so the kernel is ~1e-12 out and flips the f32 rounding about once
in 200,000 pairs. The counterexample is 3500/2024's cliff record 10557 (roll 3.543688 against the
f64 spelling's 3.5436883, quotient 0.0003 ulp from the midpoint). Transcribed as `quat::atan2`;
the early-outs (zeros, `2^26` gaps, `y/x` below `2^-13`) are delegated, not transcribed.

### `asinf` (`0x181bd0a54`) — read, then reached, then ported (2026-09-03)

Unlike `atan2f` this one is real. It shares `acosf`'s rational `R(z)` bit for bit (same six
coefficients at `0x181c83a18` onwards) but is **f32 throughout**, with no double in the body:

| branch | reduction | result |
|---|---|---|
| `exp < 0x71` (`\|x\| < 2^-14`) | — | returns `x` |
| `\|x\| < 0.5` | `z = x*x` | `\|x\|·R + \|x\|`, sign restored |
| `0.5 <= \|x\| < 1` | `z = (1-\|x\|)/2`, `s = sqrt(z)` | `pio4_hi - (p - q)`, `head = s & 0xffff0000` |

Two departures from fdlibm that only the disassembly settles: the tiny-argument cutoff is `2^-14`,
not `2^-27`, and the `|x| > 0.975` shortcut is **absent**, so every `|x| >= 0.5` argument takes the
`head`/`correction` arm. It splits at `pio4_hi` (`0x3f490fda`), not `pio2_hi`; `pio2_lo` is
`0x33a22168`.

Measured against `(x as f64).asin() as f32`: **19,654 of 300,000** arguments in `[-1, 1]` differ,
always by exactly one ulp. That is a genuine divergence at the function level.

The rational is **not** fdlibm's `pS`/`qS` shape, which is what a transcription from memory gets
wrong. It is a degree-4 numerator over a degree-1 denominator, with the association the disassembly
emits and the constants read from `.rdata` at the addresses the RIP-relative operands name:

```text
p = (((C34 - z*C1c)*z - C20)*z + C24)*z          C1c 0x3b81ce6b   C20 0x3d678bdd   C24 0x3e3c94dc
q = C30 - z*C2c                                  C2c 0x3f561f0d   C30 0x3f8d6fa5   C34 0xbc5b3fe1
```

`0x181c83a10`, four bytes below `pio2_lo`, is the ASCII `"asin"` the domain-error report passes to
`_invalid_parameter`. That is the cross-check that this block belongs to this function rather than a
neighbour's, and it costs one `od`.

**For a long time nothing in the corpus reached an argument that separated it from
`(x as f64).asin() as f32`, so it was read and left unported.** That ended when the `.map`'s prefab
section became an oracle: of its 682 `Decor` records at `12345`/`1000`, **13 were one ulp out in `x`
— the `asinf` term — with `y` and `z`, the two `atan2f` terms, exact.** A residual confined to one of
the three components names its own cause. Transcribed as `quat::asinf`, all 682 go exact, and both
chains are unchanged elsewhere: 1000 stays 36 chained / 2 failed and 4500 goes to 80 / 3, with
`verify:all` unmoved.

Worth recording that the cheap substitute was tried first and **is a different function**: Rust's
`f32::asin` is the UCRT's `asinf`, not the one statically linked into `UnityPlayer.dll`, and it
closes 7 of the 13. A one-ulp improvement that is not exact is the shape of a *wrong* answer that
happens to be close, and `unity/quat/tests.rs` pins both substitutes as distinguishable so nobody
simplifies the transcription away.

## `Quaternion::eulerAngles` — and the server's DLL is a different build

> Second, independent read of the same icall — the `main` lane's, merged 2026-09-03. It does not
> supersede the section above and is not a duplicate of it: that one reads the routine, this one
> reads the *build difference* and the round trip's place in `World.AddPrefab`. Where they overlap
> they agree. Which caller owes the round trip is settled in docs/history/CONSOLIDATION.md.

`World.AddPrefab` does `rotation = Quaternion.Euler(rotation.eulerAngles)`, and that round trip was
the project's last open per-cell miss (PERF-PLACERS). Reading it turned up a trap worth recording
first: **`C:\rustserver\UnityPlayer.dll` is not the build the earlier sections read.** Its icall
names have no `Internal_` prefix on `AngleAxis`/`LookRotation`, and its arrays are elsewhere:

| array | file offset | note |
|---|--:|---|
| `const char* names[]` | `0x18d3640` | `.rdata` file `0x185dc00` -> VA `0x18185f000`, so VA = file + `0x180001400` |
| `void* funcs[]` | `0x18cc9c0` | |

Step 4 of the recipe is not enough on its own here: the longest `.text` run in `.rdata` overshoots
the real array by four entries, so an index taken from run boundaries is off by four. **Align the two
arrays by signature instead.** `funcs[i]` for a `Vector3 -> Quaternion` icall must be a thunk whose
epilogue copies 16 bytes; for `Quaternion -> Vector3`, 12 (`movsd` + `mov dword`). Two such matches
fix the offset, and the Lerp/Slerp clamp pattern (`comiss 0; minss 1.0` on `xmm2`) cross-checks it.

| name | index | thunk VA | body |
|---|--:|---|---|
| `Quaternion::Internal_FromEulerRad_Injected` | **2135** | `0x1800f0890` | `EulerToQuaternion` `0x18058a8b0` |
| `Quaternion::Internal_ToEulerRad_Injected` | **2136** | `0x1800f08c0` | `NormalizeSafe` `0x180045f10`, then `QuaternionToEuler` `0x18058b0f0` |

`Internal_ToEulerRad` is two calls, not one. `NormalizeSafe` tests `1e-5f` (`0x3727c5ac`) against the
**magnitude**, not its square, returns identity below it, and **divides** each component — the same
divide-don't-reciprocate shape `AngleAxis` and `MatrixToQuaternion` have.

`QuaternionToEuler` at `0x18058b0f0` is the `kOrderZXY` specialisation; the order argument is stored
and never read. Its two `lea`/`cmp` pairs against `0x18007ecc0` are a template's null-callback test
and are constant-false, so both `atan2f` (`0x181825154`) and `asinf` (`0x181824b24`) always run.

```
test = z*y - x*w
Z1 = w*z + x*y                 X2 = test + test
Z2 = ((y*y - z*z) - x*x) + w*w
if (0.499999f > |test|)                     // 0x3effffde; NaN takes the else
    Y1 = (w*y + x*z) + (w*y + x*z)          // recomputed, not 2*
    Y2 = ((z*z - x*x) - y*y) + w*w
    ez = atan2f(Z1 + Z1, Z2)
else
    a = Z1;  b = x*w - z*y;  c = x*y - w*z;  e = z*y + x*w
    Y1 = c*b + e*a;  Y2 = e*b - c*a;  ez = 0
ey = atan2f(Y1, Y2)
ex = asinf(X2 < -1 ? -1 : min(1, X2)) * -1.0f     // -1.0f is a loaded constant, 0xbf800000
```

The three lengths all associate left and the `+ w*w` is last, which is the same house style as
`Slerp`'s dot product — but the *singular* branch is the part no reimplementation gets right: `ez` is
forced to zero and `ey` comes from four products that share no term with `Z1`/`Z2`. Measured
consequence: at `x = +90` the decomposition reports `y - z`, at `x = -90` it reports `y + z`.

The wrap into `[0, 360)` is **managed**, not native — `Internal_MakePositive` in
`UnityEngine.CoreModule.dll`, with `negativeFlip = -0.005729578f` (`0xbbbbbf2f`, i.e. `-0.0001` rad in
degrees) and `positiveFlip = 360f + negativeFlip` narrowing at the local. The getter's `* 57.29578f`
is `Vector3 operator *`, three stores into `float` fields, so it evaluates wide and rounds once.

Transcribed in `worldgen/src/unity/quat.rs` as `euler_angles` / `add_prefab_round_trip`. It took **eleven
height cells and one splat byte to zero** across orders 124/125/126/134 with no other stage moving.

**Corrected 2026-09-02 — the round trip splits in two.** `World.SpawnPrefab` runs
`ApplyTerrainPlacements` and `ApplyTerrainModifiers` *before* `prefab.Spawn`, so those see the raw
un-normalised local rotation; only the spawned `Transform` is normalised, by Unity's rotation setter.
`terrainmodifier::apply_all` and `terrainplacement::apply_all` therefore use
`add_prefab_euler_round_trip` (Euler only); `add_prefab_round_trip` (Euler + normalise) is for the
spawned-transform oracle alone. See docs/perf/PERF-PLACERS.md.

## `Quaternion::FromToRotation` — icall 2397, and why three guesses in a row lost

`UnityEngine.Quaternion::Internal_FromToRotation_Injected`, name string at file `0x1cb2668`, name
array index **2397**, function VA **`0x1800b6b40`**, in the **steamcmd** build. Neighbours
cross-check: 2396 `Vector3::Internal_RotateTowards_Injected`, 2398 `Quaternion::Internal_Inverse_Injected`.

It settles an address this document had already met but not named: the `0x180582a70` that
`LookRotation` falls back to is **`FromToRotation(Matrix3x3f*, from, to)`**.

The wrapper is `FromToQuaternionSafe`, inlined:

```
fromMag = sqrt((f.x*f.x + f.y*f.y) + f.z*f.z)        // x first
toMag   = sqrt((t.x*t.x + t.y*t.y) + t.z*t.z)
if (1e-5f > fromMag || 1e-5f > toMag) return identity      // 0x181f3e4f0
FromToRotation(&m, f / fromMag, t / toMag)           // divss, componentwise
return MatrixToQuaternion(m)                         // 0x180586510, already transcribed
```

`FromToRotation` (`0x180582a70`) is Möller-Hughes, column-major, and four of its details are not in
the published routine:

```
v = Cross(from, to)
e = (f.y*t.y + f.x*t.x) + f.z*t.z                    // y first, like Slerp's dot
if ((double)e >  0.999999) -> identity matrix        // comisd vs 0x181f3e8e0, a DOUBLE
if ((double)e < -0.999999) -> antiparallel arm       //          0x181f3eef0
h = (1.0f - e) / ((v.y*v.y + v.x*v.x) + v.z*v.z)     // NOT 1/(1+e); a divide; y first again
m[0]=v.x*hvx+e  m[3]=hvxy-v.z  m[6]=v.y+hvxz
m[1]=v.z+hvxy   m[4]=(v.y*h)*v.y+e  m[7]=hvyz-v.x    // m[4] recomputes h*v.y; there is no hvy
m[2]=hvxz-v.y   m[5]=v.x+hvyz  m[8]=v.z*hvz+e
```

The antiparallel arm is a 180° turn about `w = u x from`, `u` being the yz-plane perpendicular to
`from` (falling back to the xz one when `f.y²+f.z² < 1e-6`, `0x181f3e4cc`). The matrix is symmetric
and the disassembly `mov`s the three duplicates across rather than recomputing them, which is what
identifies the shape. It normalises by **reciprocal multiply** where the wrapper **divides** — the
same two-codings-of-normalise split `Slerp`/`OrthoNormalVectorFast` has.

**`h` is the whole story.** `1/(1+e)` and `(1-e)/|v|²` are the same number in exact arithmetic
(`|v|² = 1-e²`) and a different float. Guessed spellings of this function scored 6, 26 and 28 of 54
segments on `GenerateDungeonBase`; the transcription scored **52**, and the two stragglers are a
negative zero the capture cannot record (below). Note the shape of the failure: an offline sweep of
every plausible spelling clustered at 23-30 of 49 with none approaching 49 — BIT-EXACT-METHOD §4
saturation, which is the signal to stop searching and disassemble.

## The probe cannot write a negative zero

`Trace.WriteJson` is `JsonConvert.SerializeObject`, and Newtonsoft on the game's .NET
Framework-era Mono renders `-0f` via `ToString("R")`, which **drops the sign**. Measured across
`dungeon.json`, `prefabs.json`, `paths.json` and `monuments.json`: 14,415 zero-valued numbers, **not
one negative zero**, against 184 ordinary negative numbers in `dungeon.json` alone.

So every float fixture in `traces/` is ambiguous at zero, on the input side as much as the oracle
side, and a `to_bits` scorer will report a miss it cannot arbitrate. That is the right behaviour —
`-0.0 == 0.0` is the equality §3 forbids — but it caps any stage that can produce a signed zero.
The fix is a `JsonConverter` for `float`/`double` in `Trace`, and it needs a capture to validate, so
it is **not** applied here.

## Burst's trig — `lib_burst_generated.dll`, and how to find a function with no symbol

Everything above reads `UnityPlayer.dll`, where the icall name table gives you an address. Burst AOT
output has no such table: `RustDedicated_Data/Plugins/x86_64/lib_burst_generated.dll` exports 1,926
symbols and every one is a hash (`a08d54099ea2b3f3f7187d8cb345204e`). There is no name to look up.

**Find the function by its constants instead.** A transcendental's coefficients are a fingerprint.
Convert the candidate constants to f32 bytes, search the file, map the offset to a VA through the
section table (`.rdata` VA `0x1800bb000` at file `0xba400`), then `objdump -d -M intel` and grep for
the VA in the RIP-relative comments. Include a control constant that should not be present — a
search that finds everything proves nothing.

This settled all three open questions in `worldgen/src/math/mathx.rs::Trig` at build 24253458:

| question | answer | evidence |
|---|---|---|
| is the polynomial fused? | **no** — separate `vmulss`/`vaddss` in both the SSE and AVX variants | 462 `vfm*` exist elsewhere in the module, so this is a choice, not a capability limit |
| `acos` = SLEEF `xacosf` or `pi/2 - asinf`? | **`xacosf`** | near/far branch, `vsqrtss` on the far arm, the `mulsign` pair as `vmovd`/`xor` with the sign mask, `pi/2` at `0x1800bb574`, `pi` fixup at `0x1800bb578` |
| which `sin` range reduction? | SLEEF's **three-term ≤125 fast path**, not the four-term split | multiplier `1/pi`, threshold `125.0`, `-3.1414795 / -0.00011315942 / -1.9841873e-09`, summing to `pi` |

The acos coefficients occur exactly once in the file and are referenced from exactly two sites (one
SSE, one AVX), so there is no third FMA variant to worry about. `Trig::BurstFused` and
`Trig::BurstAsin` are therefore not what shipped, and the `Trig::Burst` default was already right.

The association the port insists on is confirmed in the machine code: `u * (x2 * x)`, two separate
`vmulss`, not `(u * x) * x2`.

**Still true at build 24983602** (2026-09-03). `lib_burst_generated.dll` and `RustNative.dll` both
have a byte-identical `.text` across that update, so every address above still resolves. The only
`.rdata` movement is a 31-byte build-hash string at `0x1800bcf98`
(`bbf0ee5d…` → `c07f20c6…`); `pi/2` and the `pi` fixup are unchanged bytes at the addresses quoted.
Re-check this the cheap way before trusting the addresses on a later build: hash `.text` in both
DLLs against `C:\rust-builds\287-24253458\Plugins-x86_64\`, and only re-run the fingerprint search
if it differs.

**One real discrepancy.** `sin_sleef` transcribes SLEEF's `PI_A/B/C/D` (the four-term large-range
split) under the name `PI_A2`; the shipped code uses `PI_A2f/B2f/C2f` (three terms, `|d| <= 125`).
This is invisible to every current test because erosion calls `sin` on `[0, pi/2]`, where
`q = round(d/pi) = 0` and every reduction term is multiplied away. It is wrong for any argument that
makes `q` non-zero, so fix it before `sin` is used anywhere else.

## Next functions to read this way

Anything reached by InternalCall is now a lookup rather than a research project. Likely callers in
the remaining stages: `Quaternion::Internal_Slerp`, `Vector3::Internal_OrthoNormalize`,
`Mathf::PerlinNoise`, and the `Physics` raycasts that monument placement uses — `OverlapBoxNonAlloc`
is the one `CheckEnvironmentVolumes` needs, and it is the last gate with no port and no oracle.

## Patching the game to ask it questions

Everything above reads code. The other half of the loop writes a probe that makes the game answer,
and it has its own traps — all three of these cost a capture run at size 4500.

**Never Harmony-patch a generic method.** Mono shares one native body across every reference-type
instantiation, so a patch on `Prefab.Load<MonumentInfo>` also fires for `Prefab.Load<DungeonGridInfo>`
and hands it an array whose element type does not match. `GenerateDungeonGrid` died with
`ArrayTypeMismatchException` and the whole world came out wrong. Patch a non-generic caller instead
— a prefix on `PlaceMonuments.Process` that calls the generic method itself is safe, because
*calling* through reflection instantiates normally.

**`AccessTools.Method` resolves the name before the signature.** With eight `Prefab.Load` overloads
it throws `AmbiguousMatchException` rather than returning null. Enumerate `GetMethods` and match the
parameter list by hand when a name is overloaded.

**Isolate every optional patch.** That exception propagated out of the mod's load hook and silently
skipped `Baseline.Patch`, so the run produced no `prefabs.json` at all — a trace that looked like it
had merely lost one file. Each `*.Patch(harmony)` now runs inside its own try/catch.

**Placement rules are not components.** `TerrainFilter`, `TerrainAnchor`, `TerrainCheck`,
`WaterCheck`, `DecorComponent` and `EnvironmentVolumeCheck` live in `PrefabAttribute.Library`, keyed
by prefab ID, and are read with `Attribute.FindAll<T>(ID)`. Dumping
`GetComponentsInChildren` returns empty arrays for all of them on all 82 monument prefabs — which
looks exactly like "this prefab has no rules" rather than like a bug. `TerrainPathConnect` *is* a
real component; it is the exception.

**A trace directory is keyed by size and seed, so two runs collide.** Clear it between captures, or
the new run's files sit beside the previous build's and nothing says which is which. Same rule as
docs/guides/BIT-EXACT-METHOD.md section 3: an oracle and its input must come from one run.

**A reflective field walk must not reach a live `UnityEngine.Object`.** `FieldWalker` stops climbing
the *base* chain at the Unity boundary, but nothing stops it recursing into a field whose value is a
MonoBehaviour. Dumping `MonumentInfo` at depth 10 walked `DungeonEntrance` into the live object
graph and took the Mountains stage from 1.8 ms to **312 s** — the run was still correct, just 1000×
slower, which reads as a hang rather than a bug. Rule attributes are flat data; depth 3 is enough.
Compare a stage's timing against a known-good trace before trusting a capture that feels slow.

**Flush a dump as soon as it has something, not at the end of the run.** Generation continues for
minutes after the last stage you care about (cliffs and decor are ~40% of it), and anything written
only in `Baseline` is hostage to all of it. Writing per stage is cheap and idempotent.

**Start the server detached.** Launched from a backgrounded shell command it is a child of that
process, so when the harness stops the task the half-finished generation dies with it — at a stage
that looks arbitrary. `Start-Process` with the env vars set in the parent session survives.

**Capture only what a stage reads.** At size 4500 a snapshot pair is 190 MB, and `water.bin` and
`alpha.bin` are 64 MB of that which no ported stage has ever read — they are now behind
`MAPX_SNAPSHOT_FULL=1`. `world.json` (56 MB) and `layers/` are reference dumps, not fixtures:
`Context::load` reads only `height`/`biome`/`topology`/`splat`/`placement`, and the oracles are the
small `.bin` files. Pruning those took `traces/` from 2050 MB to 856 MB with every check still
passing.

**Kill the run once the stage you want has been captured.** Generation continues for minutes past
the early stages, and cliffs and decor are ~40% of it. `PlaceMonuments@15` lands about ninety
seconds in, before erosion — waiting for the process to exit on its own costs five extra minutes of
full-load CPU for nothing.

**Prune `prefabAttribute` before dumping a rule array.** The asset survey
(`probe-run.ps1 -MonumentSurvey`) resolves the rule arrays for all 82 monument prefabs, and each
rule serialises its `prefabAttribute` — a recursive `AttributeCollection` graph that the writer
follows into every neighbouring prefab. The result is **1,009 MB of JSON carrying ~200 bytes of
answer**: 9.3 million `"$depth"` markers against 416 actual filters. The survey's whole output is
"which prefab has a non-empty `terrainFilters`", and the fields that matter are `Filter`,
`CheckPlacementMap`, `CheckTerrainBounds`, `CheckTopologyRadius` and the transform.

Two consequences. Cap the walk at the rule object and drop `prefabAttribute` — that is a ~1000x
reduction with nothing lost. And until that lands, **do not parse the file with
`json::read`** (the since-removed `worldgen prefabs` did): `json::read` builds the whole `Value` tree, so a gigabyte of input becomes
many gigabytes of process. Stream it instead; `awk` on the four gate keys answers the survey in
seconds, and PLACEMENT-SPEC §5 records the result so the file does not need re-reading.

## PhysX raycast investigation log (`worldgen/src/unity/procobj/raycast.rs`)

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
(`0x181aed47c`, 35 packed ops) is the BV4 SIMD variant. `scratchpad/refsites.py` is the recipe:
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
