# Custom generator settings

`worldgen generate` takes RustMaps' `CustomMapSettings` JSON verbatim (`--custom`) or the game's
own `WorldConfig` JSON (`--world-config`). Any setting this build cannot reproduce is **refused by
name**. It is never ignored. An empty or all-`null` document produces vanilla output, byte for byte.

- Design and field classes: `claude_docs/research/2026-10-26-rustmaps-parity/custom-generator-field-map.md`.
- Schema: `rustmaps_v4_swagger.json` (`CustomMapSettings`).
- Code: `worldgen/src/custom/`, `worldgen/src/runtime/config.rs` and `worldgen/src/formats/worldconfig.rs`.

## CLI contract

```
worldgen generate --seed N --size N [--out maps/x.map] [--progress jsonl]
                  [--custom SETTINGS.json | --world-config WORLDCONFIG.json]
                  [--overrides OVERRIDES.json] [--validate-only]
```

`--overrides` takes a `mapx-overrides/1` file (format: `docs/guides/CUSTOM-CAPTURES.md`), the file
the probe applies, so a probe capture replays as is. It combines with `--world-config`, and with a
`--custom` file only when that file sets no stage/prefab member. A rule the port cannot apply is
refused (`invalid overrides: …`, exit 2); a stage rule matching no scheduled stage fails the run.
A prefab rule that patched no record is printed (`overrides: prefabs[i] … patched no record`): the
game is silent there too, e.g. for a folder whose stage returned early.

| case | stderr under `--progress jsonl` | exit |
|---|---|---|
| a set member is unsupported | `{"event":"error","message":"unsupported custom setting: /a/b, /c"}` | 2 |
| not a valid document (bad JSON, unknown member, wrong type, out of range) | `{"event":"error","message":"invalid custom settings: <pointer> <reason>"}` | 2 |
| bad `--world-config` | `{"event":"error","message":"invalid world config: <reason>"}` | 2 |
| `--validate-only`, accepted | `{"event":"done","map":null}` | 0 |
| settings file unreadable | `error` event | 255 |

- Paths are RFC 6901 JSON pointers, in document order, every one in a single message.
- `--validate-only` parses and checks the document, then stops. It runs no stage and needs no
  server DLL or artefacts, and it does not require `--seed` or `--size`.
- Without `--progress jsonl` the same message goes to stderr as plain text, with the same exit code.
- `--custom` and `--world-config` exclude each other, and both are `generate`-only.

With `--out maps/x.map`, every run also writes `maps/x.settings.json` (the extension is replaced).
It is one JSON line:

```json
{"custom": <the --custom document or null>,
 "post": <the post-ops applied, in the --post file format, or null for none>,
 "postApplied": ["<what each op reported>", ...],
 "source": "custom" | "world-config" | "vanilla",
 "stageOverrides": <the mapx-overrides/1 document the run applied, or null>,
 "worldConfig": <World.Config as stages read it: renormalised>,
 "worldConfigFile": <the file to give the game as +world.configfile, or null for vanilla>}
```

`post` is a valid `--post` document, so `worldgen-lab post-check --input <same config without
post members>.map --truth x.map --post <post saved to a file>` checks a `--custom` map's invariants.

`stageOverrides` is the probe's `-Overrides` file for the same world (save it to a file as is).

Keep `worldConfigFile` and `worldConfig` apart. The game renormalises on load, and renormalising
twice is not the identity, so the probe must be given `worldConfigFile`.

## Semantics

- **Renormalisation.** This is `WorldConfig.LoadFromWorldConfig`, ported in `WorldConfig::loaded`.
  - The tier weights (3) and the biome weights (4) are each divided by their sum.
  - The sum is added in double and narrowed once to `float`, which is the Mono regime. Each quotient
    is narrowed at its field store.
  - A sum ≤ 0 (or NaN) falls back to tier1 = 1 and temperate = 1.
  - Jungle is never loaded: `LoadFromWorldConfig` does not copy `PercentageBiomeJungle`, so it
    stays 0.5 whatever the file says (`26139947-1000-12345-cfg-jungle`: file 1.0, readback 0.5).
    `junglePercentage` is therefore a static override, not a config field (see the members table).
  - Vanilla weights load to themselves bit for bit.
  - JSON numbers are parsed as f64, then narrowed, as Newtonsoft does.
- **Switches.** The game checks these inside nine stages. A stage that is switched off still runs:
  it claims its input unchanged, makes no draw, and the stage seeds (`World.Seed + index`) do not move.

  | switch | stage |
  |---|---|
  | `MainRoads` | `GenerateRoadRing` |
  | `SideRoads` | `GenerateRoadLayout` `Road` |
  | `Trails` | `GenerateRoadLayout` `Trail` |
  | `Rivers` | `GenerateRiverLayout` |
  | `Powerlines` | `GeneratePowerlineLayout` |
  | `AboveGroundRails` | `GenerateRailRing`, `GenerateRailLayout` |
  | `BelowGroundRails` | `GenerateDungeonGrid` (`Tunnel`); `PlaceMonumentsRoadside` skips `tunnel-entrance` folders |
  | `UnderwaterLabs` | `GenerateDungeonBase` (`UnderwaterLab`); `PlaceMonuments` skips `underwater_lab` folders |
- **Prefab filter.** This is `IsPrefabAllowed`.
  - The test is an ordinal substring match against `assets/bundled/prefabs/autospawn/<folder>/<name>.prefab`,
    lowercased. The blacklist is checked first, then the whitelist, and the whitelist only when it is non-empty.
  - It runs at every `Prefab.Load(useWorldConfig: true)` the port has:
    - the monument stages (`PlaceMonuments`, `PlaceMonumentsRoadside`, `PlaceMonumentsOffshore`);
    - the five decor/cliff placers;
    - `PlaceDecorRoadside`;
    - the path-object stages.
  - The filter runs **before** the shuffle, so a stage re-rolls among what is left. A folder the
    filter empties makes no draw.
  - Dungeon stages load with `useWorldConfig: false` and are never filtered.
  - Entries are case-sensitive, as in the game. The translator lowercases `blockedPrefabs`.

## Supported `CustomMapSettings` members

"Inert" means accepted, and equal to vanilla only at the value shown. Every other value of any
member is refused.

| member | maps to |
|---|---|
| `version`, `allowedToSet*`, `minAmount`/`maxAmount` (unless `generate: Wanted`), `islandConfig.intensity` | inert |
| `generateRingRoad: NotWanted` | `MainRoads = false` |
| `generateAboveGroundTrainTracks: NotWanted` | `AboveGroundRails = false` |
| `removeLargePowerLines` | `Powerlines = false` |
| `removeRivers` | `Rivers = false` |
| `removeUndergroundTunnels` | `BelowGroundRails = false` (tunnel entrances placed by `PlaceMonuments` remain, as in the game) |
| `removeSmallPowerLines` | blacklist `decor/powerline-pole-climbable/` |
| `removeCarWrecks` | blacklist `decor/v3_road_vehicles` (both the plain and `_snow` folders) |
| `terrainConfiguration.tierConfig` (enabled) | `PercentageTier0..2`, missing = 0, all-zero refused |
| `terrainConfiguration.biomeConfig` (enabled) | `PercentageBiomeArid/Temperate/Tundra/Arctic` |
| `terrainConfiguration.biomeConfig.junglePercentage` (enabled section, ≠ 0.5) | static `World.Config.PercentageBiomeJungle` after `TerrainMeta.Init` (the config is built before it; only `GenerateBiome` reads it). No config file can carry it, see Semantics |
| `<monument list>[i].blocked` | blacklist the type's prefab(s), see `custom/prefabs.rs` (Small Harbor = `harbor_2`, Large Harbor = `harbor_1`, by `MonumentInfo.Bounds` 200 / 280 m) |
| `<monument list>[i].biomePreferences` | prefab `TerrainFilter.Filter.BiomeType` on every filter = (the prefab's shared mask \| Wanted) & ~NotWanted. Only for the 22 types whose filters share one mask (`custom/biomes.rs`); a Wanted biome the stage's own `Filter` excludes, or an empty mask, is refused |
| `underwaterLabsConfiguration` `blocked` or `generate: NotWanted` | `UnderwaterLabs = false` |
| `lakes`/`oases`/`canyonsConfiguration` `blocked` or `NotWanted` | blacklist `unique_environment/<lake,oasis,canyon>/` |
| `blockedPrefabs` entry, a string or `{name}` only | blacklist `name` lowercased: filters before placement and re-rolls the stage, unlike RustMaps' post-hoc removal |
| angles `Default`, resolutions `Full`, selections `NoPreference`, `riverWidth: 8` | inert |
| `riverWidth` ≠ 8 | static `TerrainMeta.Path.Rivers[].Width` after `GenerateRiverLayout.Process`: every river's `PathList.Width`, built at the literal 8, which every later river stage reads. The layout's own clearance (`baseRadius 4`) stays a literal, as in the game. Not written with `removeRivers` |
| `blockedPrefabs` entry `{name, percent: 1..100}` | post-op: delete that share of the prefabs whose path contains `name` |
| `<monument list>[i].nearbyPrefabRules[j]` `{name, distance, percent: null or 1..100}` | post-op: thin `name` within `distance` of each monument of the type |
| `<monument list>[i].flattenTerrain` with `scope: FromMonument` | post-op: flatten around each monument of the type (`distance`, `strength`) |
| `<monument list>[i].customPrefab.id` | post-op: re-place each monument of the type from `$MAPX_CUSTOM_PREFABS/<id>.map` (a RustEdit map holding the stock monument; 50 m margin) |
| `heightmapResolution`, `splatmapResolution` | post-op: downsample the layer |
| `generateRingRoad: Wanted` | stage `GenerateRoadRing.MinWorldSize = 0` (ring at any size; still not guaranteed, as in the game) |
| `generateAboveGroundTrainTracks: Wanted` | stage `GenerateRailRing.MinWorldSize = 0` |
| `terrainConfiguration.biomeAxisAngle` | static `TerrainMeta.BiomeAxisAngle` after `TerrainMeta.Init`: `TopSnowBottomDesert` 0, `LeftDesertRightSnow` 90, `TopDesertBottomSnow` 180, `LeftSnowRightDesert` 270 (no ±45° jitter) |
| `terrainConfiguration.lootAxisAngle` | static `TerrainMeta.LootAxisAngle`: `TopTier2BottomTier0` 0, `LeftTier0RightTier2` 90, `TopTier0BottomTier2` 180, `LeftTier2RightTier0` 270; `Default` with a set biome angle is biome + 90 (mod 360) |
| `<monument list>[i].desired` | prefab `PrefabParameters.Priority = Highest` |
| `<monument list>[i].amount` | prefab `PrefabParameters.Count = amount` (a nonzero stage `TargetCount` still caps the stage) |
| `<monument list>[i].tierPreferences` | prefab `MonumentInfo.Tier` = the Wanted tiers, or, with none Wanted, every tier but the NotWanted ones |
| `<monument list>[i].distanceRules[j]` with `target` = its own `type`, a whole-metre `minDistance` and no `maxDistance` | stage-wide `MinDistanceSameType` of the stage loading the type's folder — it binds every monument of that stage to its own folder-mates. Two values for one stage are refused |
| `<monument list>[i].spacing` on a `monument/roadside` type or Lighthouse | stage-wide `MinDistanceSameType` of `PlaceMonumentsRoadside` / Lighthouses; the lowest spacing wins |
| `lakes`/`oases`/`canyonsConfiguration` `generate: Wanted` | stage `MinWorldSize = 0`; with `minAmount == maxAmount = n ≥ 1` also `TargetCount = n` |
| `underwaterLabsConfiguration` `generate: Wanted`, `minAmount == maxAmount = n ≥ 1` | stage `TargetCount = n` |
| `underwaterLabsConfiguration.distanceRules[j]` with `target` an `Underwater Lab A..D`, a whole-metre `minDistance` and no `maxDistance` | `MinDistanceSameType` of the `monument/underwater_lab` stage (vanilla 1500). All four lab types share that folder, so it keeps every lab from every other lab; it binds only once `TargetCount` ≥ 2 (vanilla 1) |

The class-B rows are written in the probe's `mapx-overrides/1` model (`custom/overrides.rs`,
applied by `runtime/overrides.rs`): stage rules match on `ResourceFolder`, prefab rules on the prefab
path. The prefab rows (`desired`, `amount`, tiers) apply only to types in a monument-stage folder;
icebergs, powerlines and substations are decor and are refused.

Class-B oracle captures (build 26139947 server, port at `MAPX_BUILD=25675327`; `generate --overrides`
trace-free against the game's `proceduralmap.*.map` via `worldgen-lab mapfile --truth`). Each also
fails against a control (the vanilla map, or the same settings minus one rule):

| trace | rows covered | verdict |
|---|---|---|
| `26139947-2000-777-ovr-rings` | `generateRingRoad`/`generateAboveGroundTrainTracks: Wanted` | EXACT, all sections, 3612 prefabs |
| `26139947-3000-31337-ovr-monuments` | `desired`, `amount`, `tierPreferences`, own-type `distanceRules`, roadside `spacing`, lake `Wanted` with `minAmount == maxAmount` | EXACT, all sections, 11645 prefabs |
| `26139947-1000-12345-ovr-axis` | `biomeAxisAngle`, `lootAxisAngle`, plus a prefab `TerrainFilter.CheckTopologyRadius` rule | EXACT, all sections, 343 prefabs |
| `26139947-1000-12345-ovr-fishing` | stage `where: Description`, prefab `Count` and `TerrainFilter`, static `BiomeAxisAngle` | EXACT, 867 prefabs |
| `26139947-1000-12345-ovr-harborbiome` | `biomePreferences` (Small Harbor: NotWanted Desert/Forest/Tundra/Jungle → `Filter.BiomeType` Arctic on all 171 filters, old `-1` as tabled) | EXACT, all sections, 393 prefabs; vs vanilla the harbor stage re-rolls to `harbor_1`, roads and powerline vanish (3 → 0 paths), 796 → 393 prefabs |
| `26139947-1000-12345-ovr-jungle` | `junglePercentage` 1.0 (static, readback `config.PercentageBiomeJungle` 1.0) | EXACT, all sections, 796 prefabs; vs vanilla only biome moves (7.7% of bytes) |
| `26139947-3000-31337-ovr-labs` | lab `TargetCount` 3 + own-type `distanceRules` 2500 | EXACT, all sections, 11579 prefabs (3 labs, 211 `DungeonBase`); vs vanilla topology and prefabs move (11430 → 11579); vs the port with `TargetCount` 3 alone, topology and the `DungeonBase` records differ, so the distance rule is exercised |
| `26139947-3000-31337-ovr-riverwidth` | `riverWidth` 16 (probe `Rivers[]` fan-out, 1 river, 8 → 16) | EXACT, all sections, 11991 prefabs, 72 paths; vs vanilla every layer, prefabs and paths move (75 → 72 paths) |

`--custom` on the rings, monuments, jungle, labs and riverwidth inputs (`scripts/capture/custom/custom-*.json`)
emits the same bytes as `--overrides` on the matching `overrides-*.json`.

The labs capture was the first world with more than one lab: the trace-free `GenerateDungeonBase`
minted entrance link ids per monument, so the second lab's entrance resolved to the first's link.
They are minted per run now (`stages/dungeon_base/bake.rs`); single-lab worlds are byte-identical.

Refused today, and what each would take (A/B = a game field the probe can set too, so one capture
proves it; C = no game field, post-process with no oracle):

| member | path to support | cls | effort |
|---|---|---|---|
| `generate: Wanted` with `minAmount < maxAmount` | roll n from our own stream (never the stage seed), then the proven `TargetCount = n` path; the roll is our semantics (a product decision) | B | S |
| underwater-lab `distanceRules` other than a lab target with a whole `minDistance` | as `distanceRules` below | B | M-L |
| `riverCount`, `riverMaxLength` | a local (`num = 3`) and a step cap: probe transpiler or a replacement prune pass; a truncated river no longer reaches the ocean | B | M |
| `biomePreferences` on a type with no filter or mixed masks (Airfield, Outpost, quarries, caves, ...), Wanted outside the stage `Filter` | a new per-prefab filter in `PlaceMonuments` (patch on both sides) | B | M |
| `distanceRules` other than own-type (`Any`, `MapCenter`, categories, other names, `maxDistance`), `spacing` on non-roadside types | new checks in `TryFindSpawn` plus the relaxation ladder | B | M-L |
| oil-rig `placements`/`position`/`biomePreference` | new candidate generator in `PlaceMonumentsOffshore` | B | M |
| `trySpawningOutpostInCenter` | candidate bias or a pinned pre-placement | B | M-L |
| `modifyTiers` | stage `Filter` + `TerrainFilter` + `Tier` edits, all existing fields, but RustMaps' relaxation set is unknown | A | M (needs their semantics) |
| `desired`/`amount`/tiers on decor (icebergs, powerlines, substations), all-NotWanted tiers | none: decor placers have no priority/count meaning | — | refuse |
| `blocked` on Tunnel Entrance Transition | loaded by the dungeon grid (`useWorldConfig: false`), which the blacklist never filters; only a post-hoc removal | C | S |
| `blocked` on the god rocks, 3 Wall Rock, Anvil Rock, `?` | no prefab of that name in this build's autospawn folders | — | refuse until named |
| island, `reduceMountains`, `flattenShoreAndBay`, `matchBiomePercentages` | heightmap post-process / iterative re-generation | C | M-L |
| `allowBuildingOnRoads`, `embedCargoShipPath` | `.map` representation unknown / runtime cargo-path algorithm | C | M / L |
| `fileName`, `webhook.enabled` | service layer, not worldgen | C | S |

- post-op sub-options the `.map` cannot express or no capture supports:
  - `percent: 0` and `children` (pieces inside a prefab), on `blockedPrefabs` and `nearbyPrefabRules`;
  - `flattenTerrain.scope` `OutsideNoBuildZone` (the schema default) and `ThroughNoBuildZone`;
  - a `customPrefab.id` with no `$MAPX_CUSTOM_PREFABS/<id>.map`, or one that is not a plain file stem;
  - any post-op on a type with no single known prefab (refused at `<entry>/type`).

The post-op members (class C) are carried in `CustomPlan.post` and converted by
`worldgen/src/custom/adapt.rs`, the one place that decides which sub-options `postprocess` honours.
They are applied to the finished world in `steps` order (see `docs/guides/CUSTOM-POSTPROCESS.md`).
Percent selections are seeded by the world seed. `--post` still works alone, but is refused together
with a `--custom` file that sets post members.

## Gates

```
# from rust-seed-reversal/, release build of the tree under test
scripts/verify/golden.sh check
GOLDEN_GEN_ARGS="--custom scripts/verify/custom/all-null.json" scripts/verify/golden.sh check
GOLDEN_GEN_ARGS="--world-config scripts/verify/custom/worldconfig-vanilla.json" scripts/verify/golden.sh check
GOLDEN_GEN_ARGS="--overrides scripts/verify/custom/overrides-empty.json" scripts/verify/golden.sh check
cargo test --profile fast --manifest-path worldgen/Cargo.toml custom::      # renormalisation bits, translator, validator
```

## Oracle results

Each setting is checked against the real server (build 26139947, gated SAME by `task decomp:gate`)
running the same `worldConfigFile`. Capture with `task probe:custom -- -MapOnly -WorldConfig
scripts/capture/custom/<file>` (`docs/guides/CUSTOM-CAPTURES.md`), then:

```
task customcheck -- 26139947-<size>-<seed>-cfg-<what> [...]
```

It generates the capture's (seed, size) with its `worldconfig.json`, requires the readback
(`world.json` `config`) bit-equal to the port's `worldConfig`, compares the `.map` record by record
against the game's, and names the sections in which the game's map differs from the vanilla
reference. That last list is the control: an empty one means the setting was never exercised.

| setting | capture (`traces/`) | verdict | game vs vanilla moved |
|---|---|---|---|
| explicit default file | `26139947-1000-12345-cfgdefault` | BIT-EXACT (control: nothing moves) | nothing |
| tiers 0.01/0.04/0.05 | `…-1000-12345-cfg-tiers` | BIT-EXACT; readback `0x3dcccccc 0x3ecccccc 0x3f000000` (Mono regime) | terrain, height, splat, biome, topology, prefabs |
| biomes 0/1/0/0 | `…-1000-12345-cfg-temperate` | BIT-EXACT | terrain, height, splat, biome, topology, prefabs, paths |
| biomes 0.1/0.5/0.2/0.2 | `…-1000-12345-cfg-norivers` | BIT-EXACT; `chain`: 32 ok, 0 drift, 0 patched | terrain, height, splat, biome, topology, prefabs, paths |
| `Rivers: false` | `26139947-3000-31337-cfg-norivers` (1000/12345 has no rivers) | BIT-EXACT | River 1 → 0; every layer, prefabs, paths |
| `Powerlines: false` | `…-1000-12345-cfg-nopowerlines` | BIT-EXACT | paths |
| `SideRoads`+`Trails: false` | `…-1000-12345-cfg-noroads` | BIT-EXACT | Road 2 → 0; terrain, height, splat, topology, prefabs, paths |
| `UnderwaterLabs: false` | `…-1000-12345-cfg-nolabs` | BIT-EXACT | prefabs, topology |
| `BelowGroundRails: false` | `…-1000-12345-cfg-notunnels`, `26139947-2000-777-cfg-notunnels` | BIT-EXACT both | grid gone; 2000/777's one tunnel entrance (placed by `PlaceMonuments`) survives, as predicted |
| `PrefabBlacklist` launch site + `decor/v3_road_vehicles` | `26139947-3500-2024-cfg-blacklist` | BIT-EXACT | launch site 1 → 0, wrecks 22 → 0, every layer |
| `PrefabWhitelist: ["monument/"]` | `…-1000-12345-cfg-whitelist` | BIT-EXACT | 796 → 78 prefabs |
| `MainRoads: false` | `26139947-4500-1337-cfg-nomainroads` | BIT-EXACT | ring road (hierarchy 0) 1 → 0; Road 85 → 81, prefabs 35061 → 34539, paths 139 → 133; every layer |
| `AboveGroundRails: false` | `26139947-4500-1337-cfg-norails` | BIT-EXACT | Rail 31 → 0 (ring and layout); prefabs 35061 → 34626, paths 139 → 112; every layer |
| `PrefabBlacklist: ["decor/powerline-pole-climbable/"]` (`removeSmallPowerLines`) | `…-1000-12345-cfg-nosmallpowerlines` | BIT-EXACT | 19 telephone poles → 0; prefabs 796 → 766 (later decor re-rolls); terrain, height, splat, topology |
| `PrefabBlacklist: ["monument/harbor/harbor_2.prefab"]` (Small Harbor `blocked`) | `…-1000-12345-cfg-noharbor` | BIT-EXACT | the harbor stage re-rolls to `harbor_1`; prefabs 796 → 426; every layer but biome and water, paths |
| `PercentageBiomeJungle: 1.0` | `…-1000-12345-cfg-jungle` | BIT-EXACT, readback 0.5 (control: nothing moves, as the game never loads it) | nothing |

`PlaceMonumentsRoadside`'s `tunnel-entrance` skip is dead code in this build: its only folder is
`monument/roadside`. Entrances come from `PlaceMonuments` "Tunnel Entrances", which never skips.

**RustMaps fields now oracle-proven** (via the members above): `removeRivers`,
`removeLargePowerLines`, `removeUndergroundTunnels`, `underwaterLabsConfiguration` blocked /
`NotWanted`, `terrainConfiguration.tierConfig`, `terrainConfiguration.biomeConfig` (the four
renormalised weights), `removeCarWrecks`, `removeSmallPowerLines`, `<monument list>[i].blocked`
(Small Harbor captured on its own) and plain `blockedPrefabs` (the blacklist path),
`lakes`/`oases`/`canyons` blocked (same blacklist path, not captured per folder), `generateRingRoad:
NotWanted`, `generateAboveGroundTrainTracks: NotWanted`, `biomePreferences`, `junglePercentage`,
`riverWidth` and underwater-lab own-type `distanceRules` (overrides path).
`--custom` on `scripts/capture/custom/custom-{nosmallpowerlines,noharbor,harbor-biomes}.json` emits
the same map as the capture's own `worldconfig-*`/`overrides-*` input. No RustMaps member
maps to `SideRoads`/`Trails` or to the whitelist; both are proven for `--world-config` only.
