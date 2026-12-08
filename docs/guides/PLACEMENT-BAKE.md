# The TerrainPlacement texture bake

`Monument` and `Mountain` — the only two concrete `TerrainPlacement` subclasses — paint a prefab's
terrain patch out of authored textures. A captured `terrainPlacement` rule names those textures by
asset guid and nothing else, which looked like a capture gap and is not: see
[CAPTURE-GAPS.md](../history/CAPTURE-GAPS.md) §6b for the chain and the evidence. This is what the port does
with that finding.

Two halves, deliberately not linked at the crate level:

| half | where | what it does |
|---|---|---|
| producer | `tools/placementbake/`, built on its own | bundle -> decoded arrays -> one artefact |
| consumer | `worldgen/src/placementmaps.rs` | artefact -> `TextureData`'s five accessors |

## Why the producer is not a dependency of `worldgen`

**A cargo path dependency cannot be spelled once and work everywhere in this repo.** Path deps
resolve relative to the manifest, and this project is built from git worktrees as standard practice:

```
rust-seed-reversal/worldgen/Cargo.toml                          -> ../../viewer/crates/rustmap-assets
rust-seed-reversal/.claude/worktrees/lane-dungeon/worldgen/…    -> ../../../../../viewer/crates/…
```

One spelling, two depths; whichever is committed breaks the other. An absolute path would work only
on this machine, and vendoring by symlink has the same relative-depth problem one level down.

There is a second reason to keep them apart even if the paths agreed. `worldgen` has **zero**
external dependencies today; `rustmap-assets` brings `lz4_flex`, `texture2ddecoder`,
`rustmap-format` and `rustmap-spawn`, and it lives in a different git repository on a different
release cadence. A bundle reader is not something a bit-exactness port should recompile.

**So the coupling is the artefact, not the crate** — the same shape as the trace snapshots. The
producer lives in `tools/placementbake/`, outside any workspace, with a **machine-local absolute**
path to `rustmap-assets` in its own `Cargo.toml`. That is deliberate and is the honest cost of the
split: the tool builds on this machine and nowhere else, while `worldgen` stays dependency-free and
builds anywhere. Nothing in the `worldgen` build refers to it; the port reads the artefact or
reports that it is absent.

If the two repos are ever merged into one workspace, the absolute path becomes a normal relative
one and this note is the thing to delete.

## The artefact

Little-endian throughout.

```
magic    8 bytes  "MAPXPLM1"
count    u32      index entries
index    count * 52 bytes:
    guid        16  raw bytes of the 32 hex characters
    width       u32
    height      u32
    kind         u8  0 Short, 1 Int, 2 Vector, 3 Alpha
    flags        u8  bit 0: came through a BC7/DXT decode
    pad          u16
    offset      u64  into the body
    storedLen   u32  uncompressed
    packedLen   u32
    checksum    u64  FNV-1a 64 of the uncompressed bytes
body     count LZ4 block payloads, back to back
```

LZ4 raw block, so `worldgen`'s own `mapfile::lz4block::decompress_into` reads it and no decoder is
added. Every entry is checksummed on load; a bad artefact fails at `Bake::load`, not inside a stage.

### What is stored is what the consumer reads

The bake holds the decoded result of the accessor each map is actually read through, not the image.
The port never wants pixels.

| map | kind | stored | why |
|---|---|---|---|
| height | `Short` | i16/texel | `DecodeShort` builds the short from **r (low) and b (high)**; g and a are never read |
| topology | `Int` | 4 bytes/texel | `DecodeInt`, little-endian i32 over rgba |
| splat0, splat1, biome | `Vector` | 4 bytes/texel | `DecodeVector`, each channel `* 0.003921569f` |
| alpha, blend | `Alpha` | 1 byte/texel | both are only ever read as `.w` |
| water | — | absent | `ApplyWater` is empty in **both** subclasses |

The alpha/blend narrowing is a decision, not a fact about the format: if a subclass ever reads
another channel of those two, the artefact has to be rebuilt. That is why `kind` is recorded per
entry rather than inferred from the file name.

### Block-decoded entries are flagged

10 of 597 entries are BC7 or DXT1, and the artefact flags each one, because BC7 decoding is exact
per spec but is still a decode: bit-exactness there additionally depends on the decoder agreeing
with Unity's. Nine are alpha and biome on `gas_station`, `supermarket` and `mountain_1..5`.

The tenth is worth naming, because it refutes a claim this file used to make. **One height texture IS
block-compressed**: `excavator/excavator/terrain_clean_terrain_height.png`, `Dxt1`. A DXT1 height map
cannot survive `DecodeShort` — block compression destroys exactly the bit packing that accessor reads
— so either nothing references it or it is broken in the game too. It is baked and flagged rather
than dropped, so a consumer that does reach for it gets the flag instead of silence.

The retracted claim was "no height, topology, splat or blend texture is block-compressed anywhere",
and it was measured over the *demanded subset* while being stated about the bundle. See "Scope"
below: that is the same failure as the coverage gap, and the reason the bake is now a function of
the bundle.

## Scope: the bake is a function of the bundle, and must stay one

**Do not make this demand-driven again.** It was, once — the 551 guids one rules capture referenced
— and the rule below is the whole reason it is not now. Read this before adding a filter, a
"just the prefabs we need" list, or any other shortcut that makes the artefact's content depend on
something other than the bundle it is keyed on.

> **A derived artefact must be a function of its cache key, or the key is a lie.**

`cache_path` keys the bake on the **bundle** — path, length, mtime. When its *content* also depended
on a demand file, a short bake and a complete one landed on the same path with no way to tell them
apart. Nothing was corrupt and nothing errored; the artefact was simply missing entries nobody had
asked for yet, and the next consumer to ask got silence. `power_sub_small_1`'s five textures were in
`monuments.bundle` the entire time; Road Substations and Power Line Substations were refused at load
waiting on guids a complete bake of the same bundle already held. A key that cannot go stale, on a
thing that can, is worse than no key at all.

The same mistake appears one level down in this very file, which is why it is worth naming twice.
"No height texture is block-compressed anywhere" was measured over the *demanded subset*, stated as
a fact about the bundle, and is false of the bundle:
`excavator/excavator/terrain_clean_terrain_height.png` is `Dxt1`. Both errors have the identical
shape — **a property measured over a subset, asserted over the whole** — and neither announced
itself. Any sentence here of the form "every X is Y" is a claim about the bundle and has to be
measured over the bundle.

So: every container entry whose file name is a `TerrainPlacement` slot gets baked. `guids.tsv` is a
path -> guid lookup, not a demand list. Selection is a **closed** list of roles — an open
`_ => Vector` fallback would bake `normaltexture`, which no `Apply*` override reads, and would
silently accept any future file name as a splat.

```
597 entries   stored 1496.8 MB   lz4 298.3 MB   5.0x   260 container entries are not a slot
```

**298 MB**, up 42 MB from the demand-driven 256 MB. That 42 MB is the entire price, and it has
already paid: the bake was built against a capture of 89 monument-tier prefabs, and the later
`rules-1337-4500-assets2` capture — 384 prefabs, 132 of them carrying a `terrainPlacement`, 557
distinct texture guids — comes back **523 present, 0 absent, 34 not a slot**. A demand-driven bake
would have been short again, against a demand that did not exist when it was built.

Per-role compression says what a smaller artefact would have to attack: alpha 236x, biome 44x,
topology 8.4x, blend 7.6x, splat 3.5-4.0x, height 3.1x. Height and splat are ~60% of the total and
are close to incompressible — they are real signal.

Keep it out of git and off a full disk; nothing writes it into the tree. Treat it the way
`stages/erosion_splat.rs` treats its erosion cache: a derived file under the temp directory, keyed
so a stale one cannot be mistaken for a fresh one.

### Streamed payloads

Most of this bundle's textures carry their pixels inline, but not all. A streamed one has an empty
`image data` and an `m_StreamData` pointing into the CAB's `.resS`, and node offsets there run short
by a per-bundle skew (`sf.skew`). Three textures — two of them real `swamp_a` splat slots — were
being dropped with a warning until the producer learned to read them. **Warnings on stderr are not a
report**: they scrolled past under a `tail`, which is how a 594-entry bake looked complete.

## Running it

```
# 1. guid -> project path, from the game's own manifest (viewer's bin, reads content.bundle)
manifest content.bundle --guids guids.tsv --pool pool.tsv

# 2. where the port expects this bundle's bake to live — the port owns the key, not the producer
worldgen-lab placements --out .../shared/monuments.bundle

# 3. bake it there. guids.tsv is a lookup table; every slot in the bundle is baked.
cargo build --release --manifest-path tools/placementbake/Cargo.toml
placementbake .../shared/monuments.bundle guids.tsv --write <the path from step 2>

# 4. verify
worldgen-lab placements --input BAKE                    # every entry, decompressed and checksummed
worldgen-lab placements --input BAKE --truth GUID       # one map in full
worldgen-lab placements --input BAKE --coverage LIST    # present/absent for a list of guids

# and, for checking the bake against a second implementation rather than against itself:
placementbake BUNDLE guids.tsv --dump-raw mountain/mountain_1/heighttexture
# -> raw.bin + raw.meta, the bytes as they leave the bundle, before any decode
```

**Ask coverage questions with `--coverage`, never by grepping `--input`.** The plain `--input`
report prints a summary and *one sample entry*, not an index, so grepping it for a guid answers
"absent" for every guid including the present ones. A lane lost a measurement to exactly that and
concluded the bake was short in a place where it was not. `--coverage` takes a file of guids — bare,
or `guid<TAB>path` so a manifest slice pipes straight in — and exits non-zero on a real absence.
Water and normal maps report `N/A` rather than `ABSENT`, because they are not slots and no bundle
needs hunting for.

Measured 2026-09-01 on build 287, 597 entries, **513,274,582 texels verified against their
checksums**, and **596 present / 0 absent** against all 716 terrain-slot textures the manifest holds
under `assets/scenes/prefabs/` (the other 120 are water and normal maps). Spot checks:

| prefab / map | guid | result |
|---|---|---|
| `mountain_1` height | `0a20bb20…` | 2049x2049, short range **0..32766**, centre 0.9074345, 2070628/4198401 non-zero |
| `harbor_1` height | `d22f3060…` | 513x513, 0..895 (0 .. 0.0273149), centre 0.012848685 |
| `launchsite` height | `0667b653…` | 513x513, 454..2806, every texel non-zero |
| `harbor_1` topology | `2d037288…` | 512x512, bits `0x200400`, fnv1a64 `0aa4bcb50c6abdb9` |
| `power_sub_small_1` height | `9d3b15be…` | 513x513, **all zero** — a flat pad, and the entry two stages were refused for |
| `power_sub_small_1` topology | `b9e4d633…` | 128x128, bits `0x200400` |

The first four are byte-identical to what the demand-driven bake produced, so widening the scope
added entries and changed none.

Two of those are self-validating rather than merely reproducible:

- **32766 is `BitUtility.Float2Short(1.0f)`.** Full scale appears verbatim as the maximum of
  `mountain_1`'s 4198401 texels, so the packing, the channel order and the scale are all confirmed
  by one number that nothing in the port chose.
- `harbor_1`'s topology checksum is taken over raw rgba, so it must equal the checksum of the
  texture's mip 0 read straight out of the bundle — and it does, across two independent code paths.

## The order-11 residual is not in this module

Measured 2026-09-02 against `traces/mountain-1337-5000` at size 5000, which is the capture where
`PlaceMonuments` "Mountains" actually paints. **Note the trace**: order 11 in `1000-12345-all2` and
`4500-1337-connect` reports `bit-exact` with **no bake on disk at all** — the stage places nothing
there, so a green row against those two says nothing about this code. Baseline:

```
height 470   topology EXACT   biome 21   splat 421
```

Two candidates were named for it — the stored texels, and `get_interpolated_half`'s lerp chain.
Neither survives.

**The texels are clean.** `placementbake --dump-raw` writes one texture's bytes exactly as they leave
the bundle, before any decode; a second implementation in another language then re-derives the mip
arithmetic, the channel order and the sign and hashes the result. For `mountain_1`'s heightmap it
reproduces the bake's recorded `fnv1a64 ae9fda45b99b3778` exactly. The mip chain accounts for the
payload to the byte (16,793,604 + 5,592,404 = 22,386,008), `g` is 0 and `a` is 1 on every sampled
texel, no texel is negative as a signed short, and the range is 0..32766. Channel order, sign and a
wrong mip are all excluded.

**The lerp model makes no difference.** `Mathf.Lerp` spelled with every operation rounded to f32,
against `unity::lerp`'s double-wide intermediate, gives 470/21/421 with byte-identical first
offsets. So the wide/narrow question — real elsewhere — is not load-bearing here.

**And the residual is bounded out of this function.** Offsetting `get_interpolated_half`'s result by
a signed number of ulps and re-scoring:

| ulps | −32 | −16 | −8 | −4 | −2 | −1 | 0 | +1 | +2 | +4 | +8 |
|---|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|--:|
| height bytes | 860 | 562 | 452 | 452 | 461 | 457 | **470** | 478 | 491 | 523 | 599 |

The +1 row is the power check: the score moves, so the probe is live and one ulp is worth ~8 bytes.
But **no offset closes the residual** — the best is 452 at −4 to −8 ulps, 18 bytes of 470, and it
climbs away either side. If the whole 470 were a wrong sampled height, some offset would collapse
it. Nothing inside `get_interpolated_half` has more than ~18 of the 470 available to it, which is
the same shape of bound that closed `Matrix4x4::Inverse`.

**Splat is not texture sampling at all.** A one-ulp nudge on every channel of
`get_interpolated_vector` moves splat by **zero** bytes (421 → 421) and biome by one (21 → 22).
`Mountain.ApplySplat` and `ApplyBiome` read the height sample only through
`InverseLerp(position.y, position.y + Fade, value)`, a weight, so splat's 421 is in the weight or in
`SetSplatRaw`, not in what this module hands over. Biome's 21 is not a knife-edge in the vector read
either; whether its BC7 decode agrees with Unity's is still open, but it is not 21 bytes of rounding.

**Method gotcha, because it cost a false signal.** Stepping a float's bit pattern *down* wraps `0.0`
to `0xFFFFFFFF`, which is NaN — and this height texture is half zeros. The first negative sweep
reported 676,853 bytes differing with a max element delta of 19,321 and looked like a discovery. It
was the probe eating itself. Skip zero and non-finite values when nudging.

## Gotchas the transcription pins

`worldgen/src/placementmaps/tests.rs` has one test each; they are the mistakes worth being unable to
make twice.

- `DecodeShort` is **r and b**, not r and g. The wrong spelling agrees on every texel whose high
  byte is zero, which is most of a height map's border.
- `Byte2Float` is `* 0.003921569f`, not `/ 255f`. The two differ in the last bit for most bytes.
- `Short2Float` is `* 3.051944E-05f`, not `/ 32766f`.
- Every interpolating accessor clamps into `1..=res-2`, so **the outer ring of texels is never
  sampled** and both ends of the unit square read an interior texel. It looks like an off-by-one and
  is not.
- `GetInterpolatedInt` does not blend — a bitmask cannot be. It `RoundToInt`s to the nearest texel
  and reads it whole, and `Mathf.RoundToInt` is banker's rounding.
- These run under Mono, not Burst: `Mathf.Lerp` widens to double inside and narrows once at the
  return, which is `unity::lerp` and not an f32 chain.
