# Custom generator: post-processing (class C)

The RustMaps settings with no game equivalent (class C in
`claude_docs/research/2026-10-26-rustmaps-parity/custom-generator-field-map.md`) are applied to
the finished world just before the `.map` is written (`worldgen/src/postprocess/`). This is a
section of the custom-generator guide, kept as its own file. The world-config and
stage-override settings (classes A and B) belong to `worldgen/src/custom/`. That layer translates
a RustMaps `CustomMapSettings` into the `PostOps` struct shown here.

There is no oracle for these settings. Each one is accepted on two conditions:
1. **its invariant holds on the output.** `worldgen-lab post-check` checks this.
2. **the `.map` loads on an unmodified dedicated server.** `scripts/verify/serverload.ps1` checks
   this.

`PostOps::default()` is a no-op, and `scripts/verify/golden.sh check` is byte-identical without
`--post`.

## Running

```
worldgen generate ... --post ops.json [--names ids.json]          # applied before the .map is written
worldgen-lab post       --input in.map --post ops.json --out out.map --rules RULESDIR
worldgen-lab post-check --input in.map --truth out.map --post ops.json --rules RULESDIR
pwsh -File scripts/verify/serverload.ps1 -Map out.map -ServerDir C:/rust-builds/public-27148878
```

`generate --custom settings.json` applies the same ops from a RustMaps document, converted by
`worldgen/src/custom/adapt.rs` (supported members: [CUSTOM-GENERATOR](CUSTOM-GENERATOR.md)). The
`.settings.json` beside the map records them in this file's format.

`--rules` is a rules trace holding `monuments.json` and `decor.json`; use
`artefacts/25675327/rules/25675327-1000-12345`. `generate` loads the catalog from every rules trace
it knows of: `--rules`, the artefacts' pin, `MAPX_RULES_TRACE` and the `--schedule` trace. A
`.map` holds prefab ids only, and an id is a table entry, not a hash, so name matching needs this
catalog. On 3000/31337 it names 90% of prefabs. The rest are path objects and dungeon pieces;
they never match a name rule, and the checker reports how many there are. `--names` adds an
`{"id": "path"}` table, the output of `rustmap-assets stringpool --paths`.

A rejected setting fails at load, before the walk, with its field name.

## ops.json

```json
{ "seed": 31337,
  "heightmapResolution": "Half", "splatmapResolution": "Half",
  "blockedPrefabs": [ { "name": "v3_road_vehicles" }, { "name": "hill_cliffs_small", "percent": 30 } ],
  "monuments": [
    { "match": "airfield_1",
      "flattenTerrain": { "enabled": true, "distance": 120, "strength": "Max", "scope": "FromMonument" },
      "nearbyPrefabRules": [ { "name": "rock", "distance": 150 } ] },
    { "match": "ferry_terminal_1",
      "customPrefab": { "enabled": true, "map": "my-ferry.map", "margin": 60 } } ] }
```

- `match`, `name`: case-insensitive substrings of the prefab path. A monument is any
  `monuments.json` record.
- `percent`: 1-100. Omitted means 100. The selection takes `round(n * p / 100)` matches, ranked
  by a hash of `seed`, the rule and the prefab. It is deterministic and stable under any
  reordering of the list.
- The ops run in this order: blockedPrefabs, then nearbyPrefabRules, customPrefab and
  flattenTerrain, and resolution last. Thinning runs before the custom prefab is placed, so it
  never removes the custom content. Every op before the resampling works on the full-resolution
  grids.

### Rejected by name

| setting | why |
|---|---|
| plain-string `blockedPrefabs` | That is the game's `PrefabBlacklist`, which re-rolls placement (class A, world config). |
| `children`, `percent: 0` | The `.map` holds whole prefabs; there is nothing inside one to delete. |
| `flattenTerrain.scope` `OutsideNoBuildZone` / `ThroughNoBuildZone` | These need each monument's no-build volume, which no capture records. |
| `customPrefab.id` | This is an id in RustMaps' upload store. Pass the RustEdit `.map` as `customPrefab.map`. |
| any unknown field (`webhook`, `fileName`, ...) | `fileName` and `webhook` belong to the API server. |

## Ops and their invariants

Every op is also checked against what it may write. Prefab ops leave every layer and path
byte-identical. Terrain ops leave the prefab list, the paths and every other layer
byte-identical. The end-state check requires all seven layers, a square `height` the same size
as `terrain`, and every side layer at the splat resolution. This is the shape
`WorldSetup.InitCoroutine` loads.

**blockedPrefabs `{name, percent}`.** Deletes prefabs from the finished list. This is not the
blacklist: later stages already reacted to the deleted prefab.
- Invariant: the output equals the input with exactly `round(n * p / 100)` of the `n` matches
  deleted. Nothing else is deleted and the order is kept. At 100%, no match is left.

**nearbyPrefabRules.** Same as above, with matches limited to those within `distance` of any
`match` monument's footprint. The footprint is `MonumentInfo.Bounds` in XZ, rotated with the
prefab. The anchor itself is never deleted.
- Invariant: the same as blockedPrefabs, with the distance limit. At 100%, no match lies within
  `distance` of any anchor.

**customPrefab.** RustMaps' upload is a RustEdit `.map` holding a modified copy of a stock
monument. Its guide: "Custom prefabs require the map to contain the original Rust monument".
- That monument is the anchor; the donor map must hold exactly one.
- Every other prefab within `margin` of the anchor's footprint is the custom content.
- The content is re-placed around each target monument with the same id, using the
  anchor-to-target rigid transform.
- Not transplanted: the donor's terrain, paths and RustEdit extra layers (IO and NPC data). A
  target of a different variant is skipped and reported.
- Invariant: the input list is unchanged and is followed by one copy of the members per
  eligible host. Each member keeps its pose relative to its host to within 0.01 m and 0.05°.
  The pose error is measured with atan2, because acos of an f32 dot floors at about 0.05°.

**flattenTerrain**, scope `FromMonument`. Defaults: distance 120 m, strength Max.
- The pad height is the median `terrain` height inside the footprint, or the prefab's y when
  its bounds are empty.
- A sample at footprint distance `s` in `(0, d]` moves a fraction `w(s)` of the way to the pad.
  The strength factor `k` is Subtle 0.25, Balanced 0.5, Strong 0.75 or Max 1.0. `w = k` out to
  `0.75 d`, then a smoothstep down to 0 at `d`. A sample in reach of two targets follows the
  nearer one.
- Never edited: footprints, other monuments' footprints, and water samples (topology OCEAN,
  RIVER or LAKE).
- Both `terrain` and `height` are edited. The server loads `terrain` and sizes the terrain from
  `height`.
- Invariant: every sample outside the region is unchanged. In the core,
  `|after - pad| <= (1 - k) |before - pad| + Q/2`, where Q = 1000/32766 m. In the blend ring a
  sample never moves away from the pad and never crosses it.
- The strength values, the default strength and the 25% blend ring are our choice; RustMaps'
  are unknown.

**heightmapResolution / splatmapResolution** (Full, Half, Quarter, Eighth). The server sizes its
terrain from the bytes (`World.GetCachedHeightMapResolution` returns `sqrt(height.len / 2)`, the
splat one `sqrt(splat.len / 8)`), so each group changes together.
- Height grid (`height`, `terrain`, `water`): keeps every f-th sample, so both edges survive.
- Side layers: `splat`, `biome` and `alpha` take the rounded f x f block mean; `topology` sets
  each bit when at least half the block has it.
- Invariant: the dimensions are exact, and each value equals that definition computed from the
  input.

## Not post-processable

- island, `reduceMountains`, `flattenShoreAndBay`: later stages read the heightmap, so these must
  run before them. They are mid-pipeline height ops, not post-ops.
- `matchBiomePercentages`: needs re-generation.
- `allowBuildingOnRoads`: the mechanism is unknown.
- `embedCargoShipPath`: needs the runtime cargo-path algorithm.

## Known gaps

- Flattening does not update splat or topology, so cliff texture and the CLIFF flag stay on
  terrain that is now flat.
- Deleted monuments keep their terrain carve.
- Custom content may float or sink where the donor's terrain differs from the host's.

## Stock-server acceptance

`serverload.ps1` refuses to start (exit 2) when:
- another `RustDedicated` is running;
- free commit is under 12 GB;
- the server has Oxide or Carbon installed.

Otherwise it:
- parks `HarmonyMods/*.dll` for the run;
- serves the map on `127.0.0.1` and boots with `+server.levelurl`;
- waits for `Server startup complete`, and fails on `World File Outdated|Mismatch`,
  `Couldn't Download Level`, an exit or a timeout;
- kills the server and its children, then restores the mods.

PASS also needs `Loading custom map from <our url>` in the log and the server's cached copy
byte-identical to ours.

The target is `C:/rust-builds/staging-26139947`. It still checks `.map` container version 10 and
`procgen` 289 (`WorldSetup.cs`, `World.cs` decompiled from that build), which is what the port
writes.
