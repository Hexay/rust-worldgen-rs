# Running the port on Linux

Measured 2026-09-01. Every number here is from a run in this session, not from the doc set.

**Verdict: the port runs on Linux and the four base generators are bit-exact there.** The only code
change needed was a `dlopen` arm in `worldgen/src/terrain/native.rs`; nothing else in the crate is
Windows-specific.

## What was proven before this, and what it was not

The July capture-box work compared the **game** on both platforms — same probe, same buildid
24253458, seed 12345 size 1000: 86 of 90 artefacts byte-identical, including every snapshot and
`layers/*.bin`. That is evidence `libRustNative.so` matches `RustNative.dll`, but it is a claim
about the game, not about the port: the port had never been compiled on Linux, because
`terrain/native.rs` called `LoadLibraryA`/`GetProcAddress` from kernel32 unconditionally.

Three carve-outs from that older run still stand and are unaffected by anything below:

- `world.json` / `statics.json` are nondeterministic **run to run on the same box**, so neither is
  an oracle on any platform.
- `prefabs.json` differs Windows/Linux by 1–3 ulp on placement floats. Placement is not exercised
  by anything in this document.
- Text artefacts need CRLF normalisation before comparing.

## Symbols

`nm -D --defined-only libRustNative.so` against `objdump -p RustNative.dll`: **the five names the
port binds are spelled identically on both platforms.**

| symbol | Windows DLL | Linux `.so` |
|---|---|---|
| `generate_height` | yes | yes |
| `generate_biome` | yes | yes |
| `generate_topology` | yes | yes |
| `generate_splat` | yes | yes |
| `snoise1_32` | yes | yes |

101 exports on Windows, 633 defined text symbols on Linux (ELF exports internals the PE export
table curates away), 84 names in common. `snoise1_64`, `snoise2_32`, `snoise2_64` are present on
both as well.

## Parity result

`worldgen-lab stage --order N --trace T --size S --dll <lib>`, the same committed snapshots on both
sides. Truth byte counts are printed by the tool and are equal platform to platform, so the two
runs scored the same bytes.

| trace | order | stage | truth bytes | Windows | Linux |
|---|--:|---|--:|---|---|
| `1000-12345-all2` | 3 | GenerateHeight | 2 101 250 | EXACT | EXACT |
| `1000-12345-all2` | 5 | GenerateBiome | 1 310 720 | EXACT | EXACT |
| `1000-12345-all2` | 7 | GenerateTopology | 1 048 576 | EXACT | EXACT |
| `1000-12345-all2` | 9 | GenerateSplat | 2 097 152 | EXACT | EXACT |
| `4500-1337-all2` | 3 | GenerateHeight | 33 570 818 | EXACT | EXACT |
| `4500-1337-all2` | 5 | GenerateBiome | 20 971 520 | EXACT | EXACT |
| `4500-1337-all2` | 7 | GenerateTopology | 16 777 216 | EXACT | EXACT |
| `4500-1337-all2` | 9 | GenerateSplat | 33 554 432 | EXACT | EXACT |

Two more stages were run on both platforms to reach past the four generators, at size 4500:

| stage | Windows | Linux |
|---|---|---|
| `GenerateRiverLayout` (`rivers`) | bit-exact — 4 paths, 994 nodes | bit-exact — same 4 paths, 994 nodes |
| `GenerateErosion` (`erosion --threads 0`, 512 iterations) | height EXACT (33 570 818 B), 147.0 s | height EXACT (33 570 818 B), 156.0 s |

`rivers` matters beyond itself: it is the only run here that calls `snoise1_32`, so the simplex
entry point is verified on Linux and not merely present. Its diagnostic tally line
(`74664 32666 142670 207 358 1536 10 41 412 0 0 0`) is identical on the two platforms, so the walk
took the same branches, not just the same endpoints.

`erosion` matters because it is the one stage here with **no** native dependency — pure Rust, the
Burst-trig emulation included, compiled by two different rustc versions. It agrees byte for byte,
which is the evidence that the port's own float code is not Windows-specific either.

### The control

An `EXACT` against megabytes of committed truth cannot pass vacuously, but the loader can be wrong
in a way that looks like a pass, so: pointing `--dll` at a nonexistent path fails all four stages
with `cannot load …: cannot open shared object file`. The `.so` is genuinely loaded and used.

### The `generate_height`-first dependency

`stages/base_layers.rs::warm_up` runs `generate_height` before the other three because `RustNative`
keeps process state (14873 of 1048576 topology bytes wrong without it, measured on Windows). The
warm-up is unconditional, so the Linux runs satisfied it, and the warm-up's own height/boundary
comparison passed on both traces — meaning `generate_height` on Linux reproduces the captured map
exactly. **The negative control was not re-run on Linux**: nobody has measured what the `.so` does
when `generate_topology` is called cold. Operationally that does not matter (no caller skips the
warm-up); it is stated so nobody reads the pass as evidence the `.so` is stateless.

## Cost to run there

**Build.** `cargo build --release` — 12.3 s, clean, zero warnings-of-note. The crate has **no
dependencies at all**: no C toolchain, no `libdl` crate, no `build.rs`. rustc 1.98.0 on Linux
against 1.96.0 on Windows, and the results still agree byte for byte.

**The native library.** One file, `libRustNative.so`, 1 149 720 bytes, taken from
`RustDedicated_Data/Plugins/` of the Linux dedicated server (note: **not** the `x86_64/`
subdirectory the Windows path uses). Copying that single file to `/tmp` and running the four stages
against it there reproduces all four EXACT results — **the worker needs the one `.so`, not a game
install.**

Its requirements are much lighter than `RustDedicated`'s: `libstdc++.so.6`, `libm`, `libgcc_s`,
`libc`, and versioned symbols topping out at **GLIBC_2.29, GLIBCXX_3.4.22, CXXABI_1.3.11**. So the
"base must be Ubuntu 22.04 / glibc 2.35" constraint is a `RustDedicated`/`UnityPlayer.so`
constraint, not a `libRustNative.so` one — Debian 11 (glibc 2.31) is sufficient for a worker that
only loads the `.so`.

**Memory and time**, size 4500, per stage process (peak RSS, `/usr/bin/time`):

| | 1000 | 4500 |
|---|--:|--:|
| peak RSS, base stages | 26 MB | 598 MB |
| wall, base stages | 0.15 s | 2.5–4.8 s (dominated by reading the 141 MB snapshot) |
| peak RSS, erosion at 16 threads | — | 1114 MB |

**A worker sized for 4500 needs a little over 1 GB of RAM**, and erosion sets that ceiling, not the
base layers — which answers `PORT-STATUS` §D.3's "unmeasured" for the erosion stage at least.

**Trace data.** The four stages read only snapshots 001/003/005/007/009 (the `-in` dirs are
`same-as.txt` pointers into the previous stage's output) plus `world.json` and `stages.jsonl`:

| trace | subset the four stages read | whole trace |
|---|--:|--:|
| `1000-12345-all2` | 45 MiB | 831 MB |
| `4500-1337-all2` | 754 MiB | 14 GB |

So proving parity on a remote box costs a 45 MiB copy at size 1000 and 754 MiB at 4500 — not the
14 GB the directory suggests. `traces/` is gitignored, so it has to be copied out of band either
way.

## Where this ran, and the blocker

**`dokploy-srv` is unreachable.** Three attempts over the session: `ssh -o ConnectTimeout=45` and
ICMP both time out against 5.231.108.83 — not auth, not a changed key, no TCP at all. The
`/opt/mapx` install described in the memory notes could not be inspected and the box's Debian 11 /
glibc 2.31 environment was not exercised.

Everything above was measured instead on **WSL2 Ubuntu (kernel 6.18, glibc 2.43, 16 cores, 7 GB)**
with the Linux dedicated server already installed at `/opt/mapx/steam`, buildid **24253458** — the
same buildid as the Windows install at `C:\steamcmd\...\rust_dedicated` that produced the Windows
column. That is a real Linux x86-64 ELF run of the real Linux `.so`, so the parity claim stands;
what it does not cover is an older-glibc distro, which the symbol-version table above says should
work but nobody has run.

## Not covered

- The `rivers` and `erosion` inputs come from snapshots 019/021 rather than the base-layer subset,
  so reproducing those two rows needs more of the trace than the 754 MiB quoted above.
- Every stage other than the four base generators, `GenerateRiverLayout` and `GenerateErosion` is
  untested on Linux. That includes all of `PlaceMonuments` — and `prefabs.json`'s 1–3 ulp
  Windows/Linux difference lives exactly there.
- No end-to-end `(seed, size) → .map` run exists on any platform (`PORT-STATUS` §D.4), so "the
  worker works" is still a statement about stages, not about a product.
- Nothing was run on a non-WSL kernel or on glibc older than 2.43.
