# Scope: removing the `RustNative.dll` dependency

> **Proposal, not adopted.** None of the `native:*` tasks in §5 exist; the measuring scripts are in
> `scripts/native/`. Measurements are build 24983602 (286).

The port FFIs into the game's own native library for six symbols. This measures what porting them
would actually cost, and proposes the `native:*` tooling that makes both the port and the monthly
re-check repeatable — the counterpart to `decomp:*` for code no managed decompile can see.

Measured 2026-09-03 against
`C:\steamcmd\...\Plugins\x86_64\RustNative.dll` (1,615,184 bytes, build 24983602). Method is
docs/spec/NATIVE-READING.md's; the scripts are in `scripts/native/`.

## 1. What we call, and who calls it

| symbol | managed name | used by |
|---|---|---|
| `generate_height` | `GenerateHeight` | `stages/base_layers/layers.rs`, via `base_layers.rs` |
| `generate_biome` | `GenerateBiome` | same |
| `generate_topology` | `GenerateTopology` | same |
| `generate_splat` | `GenerateSplat` | same |
| `snoise1_32` | `NativeNoise.Simplex1D` | 11 stage files + 3 CLI tools |
| `turbulence_32` | `NativeNoise.Turbulence` | `stages/decor/valuenoise.rs` |

`snoise1_32` is the wider dependency: every path-width sampler rides on it, so
`river_layout_stage`, `river_terrain`, `river_texture`, `river_topology`, `road_terrain`,
`road_texture`, `road_topology`, `rail_terrain`, `terrain_carve`, `water_colliders` and the `cost`
/ `rivers` / `samplers` tools all load the DLL for one 219-byte function.

`NativeNoise` exports 17 further entry points (`Billow`, `Ridge`, `Sharp`, the `IQ` and `Warp`
variants, `Jordan`, `Simplex2D`, the `sdnoise` derivative forms). Nothing we have ported calls them
yet; they share one simplex kernel, so porting that kernel covers the family.

## 2. The native surface, measured

`.text` is 798,496 bytes over 2,452 unwind ranges, 100 exports, imports **only** KERNEL32 and
PSAPI. Static call closure of the four generators, following direct calls and tail jumps:

| entry | ranges | bytes | of which float-math ranges | bytes |
|---|--:|--:|--:|--:|
| `generate_height` | 85 | 19,314 | 6 | 6,449 |
| `generate_biome` | 85 | 16,727 | 6 | 3,862 |
| `generate_topology` | 124 | 53,556 | 21 | 32,847 |
| `generate_splat` | 73 | 12,785 | 2 | 1,457 |
| **all four** | **136** | **63,321** | **27** | **40,617** |

63 KB is **8.5% of `.text`**, and 109 of the 136 ranges contain no float arithmetic at all — they
are MSVC runtime plumbing (heap, SRW locks, locale, unwinding, AVX `memcpy`) that a port replaces
rather than reproduces. Of the 27 that do, **16 are identical-size clones** (1,782 bytes each, one
per topology layer, one `mulss` apiece — graph builders, not kernels). Collapsing them leaves
**10 distinct math bodies, ~11.5 KB**.

Two facts make the static closure trustworthy, and they are the reason this is tractable at all:

- **All 46 indirect calls in the closure resolve to the import address table** (`0x1800c4000`
  onwards — KERNEL32/PSAPI). There is no virtual dispatch in the maths, so nothing is hiding behind
  a function pointer. The single `call [rax+0x10]` sits in `std::string` SSO code on the logging
  path.
- **`.text` is byte-identical to the archived `287-24253458` build** even though the file MD5
  differs (`c37958fb…` vs `b6773c80…` — timestamp and debug directory). The native code has not
  moved across the update the managed diff *did* see.

### The generators are trampolines

`generate_splat` is 250 bytes: derive the stage seed with the `shl 13 / xor / shr 17 / xor / shl 5`
xorshift, `cvtsi2ss` it into float parameters, build an argument struct of eleven pointers, tail-call
the worker. `generate_height` is 3,243 bytes of the same shape — 106 float instructions, all
parameter derivation, then six calls. The per-cell work is downstream.

### `snoise1_32` / `turbulence_32` are the easy half

`turbulence_32` is an eight-instruction fBm loop over `snoise2_32` (`0x18007cc90`): multiply by
frequency, accumulate `noise * amplitude`, scale frequency by lacunarity and amplitude by gain,
multiply the sum by a trailing scale. `snoise1_32`/`snoise2_32` are textbook simplex with a
permutation table at `.data+0x17b5c0` and gradient tables at `+0x17bdc8`/`+0x17bde8`. Straight-line
`ss` arithmetic, no calls, no branches beyond the corner tests. This is the same class of work as
the `acosf` and `atan2f` transcriptions already in `worldgen/src/math/crt.rs`.

### The hard half is the CRT, again

`generate_height` calls `0x1800a4500` and `0x1800a4a90` directly. Both are UCRT `sinf`/`cosf`:
`pi/4` threshold (`0x3f490fdb`), promote to double with `vcvtss2sd`, FMA polynomial, return through
`vcvtsd2ss`. `0x1800b1350` is the double-precision `exp`/`pow` kernel with its table at
`0x180161320`. 40 FMA instructions across the four.

**Each of these opens with `cmp DWORD PTR [0x180180254], 0` / `je <other implementation>`** — a
runtime dispatch flag set from `cpuid` at library init. There are two code paths per transcendental
and the map depends on whichever the host CPU selects. This is the single biggest risk to the
estimate below and it is cheap to test before committing to anything (§5).

Note the closure contains AVX (101 `ymm` instructions) but no `cpuid` of its own; the `ymm` sites
are the two runtime `memcpy` variants, not maths.

## 3. What porting buys

1. **The worker loses its last binary dependency.** docs/deploy/LINUX-WORKER.md's deploy currently ships a
   1.1 MB platform-specific blob and carries an open Windows/Linux parity question. A reimplementation
   ends both.
2. **Four PORT-STATUS rows stop being vacuous.** §B lists the base generators as *ported but
   unverified*: they score EXACT, but a PASS through an FFI proves the call path, not a
   reimplementation. This is the `vacuous-boundaries` failure mode at the largest possible scale —
   a third of the map's bytes are currently validated by calling the thing they are validated
   against.
3. **It closes the last blind spot in the monthly diff.** docs/guides/DECOMP-DIFF.md §"What it does not cover"
   names the base layers explicitly: a Facepunch rebuild of `RustNative.dll` changes every map and
   no managed decompile sees it. Today nothing would tell us.

Point 3 is worth having *without* the port, and it is much cheaper — hence the tooling ordering in
§5.

### Distribution

The motivating reason may be a fourth: the worker deploy currently **redistributes** a Facepunch
binary. Removing the FFI means the shipped artifact contains none of their compiled code. Note what
that does and does not change:

- **Partial porting buys nothing here.** One remaining FFI symbol and the worker still needs the
  DLL, so on this motivation the payoff lands only after step 5 and topology stops being optional.
  On the monthly-diff motivation, step 1 alone pays.
- **Development still uses the DLL**, as the oracle (§4). Reading a legitimately obtained copy
  locally is a different act from shipping it.
- **A transcription derived from disassembly is not clean-room.** This is not a new category for the
  project — the managed side already decompiles with ILSpy and quotes bodies verbatim in the spec
  docs — but it should not be recorded as though porting makes the question go away. Reverse-
  engineering clauses in an EULA are a contract matter separate from copyright, and neither is
  settled here.

One concrete mitigation, measured 2026-09-03: **the simplex kernel's data tables are not Facepunch's
values.** The permutation table at `.data+0x17b5c0` is Ken Perlin's published table
(`151, 160, 137, 91, 90, 15, 131, 13, 201, …`, duplicated to 512), and the gradients at `+0x17bdc8`
/`+0x17bde8` are the standard 8-direction 2D set — the four axes and the four normalised diagonals
(`0.707106769`). Both can be sourced from public reference material rather than extracted from the
binary, which leaves only the arithmetic structure to transcribe. That makes step 4 the cleanest
piece of the port as well as the one with the widest reach.

The transcendentals are the opposite case in one respect and better in another: `sinf`/`cosf`/`exp`
are Microsoft's UCRT rather than Facepunch's, and `atan2f` was already measured bit-identical to the
plain `(f64) -> f32` spelling (NATIVE-READING), so some may need no transcription at all.

## 4. Verification is unusually cheap here

Every other bit-exactness item in this project needs a capture: a game run, a trace directory, disk.
This one does not. **The oracle is a local DLL.** `worldgen` already loads it; a differential
harness can draw unlimited designed inputs offline and compare `to_bits`, with no server, no
`traces/` write, and no capture vintage to worry about. The blame-table loop from
docs/guides/BIT-EXACT-METHOD.md applies unchanged and iterates in seconds instead of hours.

That also means the "verify the transcription rather than search for it" rule from NATIVE-READING
is directly available: read the function, transcribe, then sweep millions of arguments against the
real one.

## 5. Proposed tooling — `task native:*`

Mirrors `decomp:*`, same shape: a committed snapshot, a diff that runs on day 0 of an update with no
game run, and a rot check. `scripts/native/` + `config.json` listing tracked binaries
(`RustNative.dll`, `lib_burst_generated.dll`, `UnityPlayer.dll`) and tracked entry points.

| task | what |
|---|---|
| `native:snapshot` | per binary: section table, export name→RVA, `.pdata` ranges, and a **normalised per-function hash**. Writes `snapshots/native/<dll>.idx` — text, diffable, committed |
| `native:diff` | snapshot vs committed: exports added/removed/moved, per-function hash changes restricted to the tracked closure, closure grown/shrunk |
| `native:closure -- <symbol>` | the reachability + math/plumbing classification in §2, so a port can be scoped and re-scoped |
| `native:disasm -- <symbol>` | one function's disassembly with `.rdata`/`.data` references resolved to float values, into `research/native/<symbol>.asm` |
| `native:icall -- <Type>::<Method>` | NATIVE-READING's steps 1–4 automated: name string → name-array index → function VA, with the neighbour cross-check and the signature-alignment fallback the `rustserver` build needed |
| `native:consts -- <f32…>` | the Burst fingerprint search generalised: find candidate constants in `.rdata`, report referencing call sites, require a control constant that must *not* be found |

Two design points that matter:

- **Hash the normalised disassembly, not the bytes.** RIP-relative operands embed addresses, so a
  raw byte hash reports a whole-file fake diff the moment anything shifts — the same failure the
  ilspycmd pin exists to prevent on the managed side. Strip operand addresses, keep mnemonic and
  operand shape.
- **Check `.text` first.** Today's measurement says a section hash answers "did the native code
  change this month" in under a second, and most months it will say no. Only spend the per-function
  pass when it says yes.

`native:icall` is the highest-value item independent of any porting: it is a recipe already proven
by hand, run often, and it has already produced one wrong-binary error that *looked verified*
(NATIVE-READING's client-vs-dedicated table). Automating it removes exactly that failure.

## 6. Suggested order

1. **`native:snapshot` / `native:diff`.** No porting. Closes the monthly blind spot and costs a day.
2. **Settle the `cpuid` dispatch question.** Read both arms of `sinf` at `0x1800a4500`, or measure:
   run the four generators on the Linux capture box and on this machine over the same inputs. Part of
   the answer already exists — LINUX-WORKER records the generators bit-exact on Linux against both
   `-all2` traces, which is evidence the two hosts agree, not yet proof the two *arms* do. If the
   arms diverge, everything below needs a target-CPU decision first.
3. **`native:icall`**, since the manual recipe is a known error source.
4. **Port the simplex family** — `snoise1_32`, `snoise2_32`, `turbulence_32`, ~700 bytes of code and
   three tables. Removes the DLL from 11 stage files and the CLI tools, and is verifiable offline in
   an afternoon.
5. **Port `generate_splat`, then `height`, then `biome`, then `topology`**, smallest first. Topology
   is 32.8 KB across 17 near-identical layer bodies and should be last; if the clone structure holds,
   it is one body ported and sixteen parameterisations.

Steps 1–3 are worth doing whether or not 4–5 ever happen. Step 4 stands alone. Only after step 5 do
the four base-layer rows in PORT-STATUS become real passes.

## 7. What this scope does not settle

- **`.pdata` ranges are not exactly functions.** MSVC splits some bodies across several unwind
  ranges — `turbulence_32` is one — so the counts above are ±a few percent, and per-function byte
  sizes are lower bounds. Fine for scoping, not for a line-by-line plan.
- **Threading.** The library imports `CreateThread` and `GetNativeSystemInfo`. Whether the
  generators partition across threads is unread. Per-cell independence makes it very likely
  irrelevant to bit-exactness, but it has not been checked.
- **The `transfer_monument_*` / `transfer_mountain_*` exports.** Nine entry points the port does not
  call and no managed caller in the snapshot closure references. Worth one look before assuming they
  are dead to us.
