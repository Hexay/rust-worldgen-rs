# rustmapgen jobs

[rustmapgen](https://github.com/S1gil0/rustmapgen) makes custom maps by running `RustDedicated` with
its `RustMapGen` Harmony mod. Each recipe compiles (`recipe.py compile`) to two files: `world.json`,
the game's own `+world.configfile`, and `job.json`, which only the mod reads. `worldgen` makes the
same map without the game:

```sh
worldgen rustmapgen-job --job job.json --out overrides.json      # exit 2: refused, let the game make it
worldgen generate --seed N --size N --world-config world.json --overrides overrides.json --out x.map
```

`rustmapgen-job` writes a `mapx-overrides/1` file ([CUSTOM-CAPTURES](CUSTOM-CAPTURES.md)), so the
same file is the probe's `-Overrides` oracle. It reads the build's schedule (default: the installed
build's artefacts, else `--schedule DIR`) to resolve step folders and the base distances
`RelaxDistances` scales.

## Mapping

Every row mirrors one write in `mod/RustMapGen.cs`; a negative value leaves the game's own.

| job key | written to |
|---|---|
| `Steps[folder].{Count,MinWorldSize,DistanceSame,DistanceOther}` | `PlaceMonuments` `TargetCount`, `MinWorldSize`, `MinDistanceSameType`, `MinDistanceDifferentType` on the instance whose `ResourceFolder` equals the key, else holds it as a comma-separated part (`State.Rule`) |
| `RelaxDistances` | both distances of every `PlaceMonuments`, after the step rule: `Mathf.RoundToInt(d * relax)`, ties to even; skipped when `Mathf.Approximately(relax, 1)` |
| `RingMinWorldSize`, `RoadRingMinWorldSize` | `GenerateRailRing` / `GenerateRoadRing` `MinWorldSize` |
| `MonumentPriority[fragment]` | prefab `PrefabParameters.Priority`; `First` is `Highest + 1` = 5 |
| `MonumentMinWorldSize[fragment]` | prefab `MonumentInfo.MinWorldSize`, plus `MinWorldSize = 0` on a roadside/offshore stage whose folder holds the fragment (`State.WantsFolder`) |
| `BiomeJungle` | static `World.Config.PercentageBiomeJungle`, clamped to 0..1 |
| `RailsideMinWorldSize` | nothing while the build schedules no `PlaceMonumentsRailside` (27148878); refused once one does |
| `Out`, `CentreStart`, `CentreGrow`, `CentreAnyTier`, `CoastFade`, `ReliefRadius`, `ReliefKeep` | nothing: read only with a refused key below |

## Refused

Exit 2, `unsupported rustmapgen job key: /Key, ...`, when a key would change the map in a way the
port has no model of. A key at its no-op value passes.

| key | refused when |
|---|---|
| `CentreMonument` | non-empty (the `TryFindSpawn` transpiler pulls draws to the middle) |
| `LandShare`, `CoastLift`, `HeightScale`, `MiddlePlateau`, `HeightProfile`, `SeaDepths`, `SeaShares` | the `GenerateHeight` postfix would rewrite heights: `> 0`, `abs > 0.001`, not ≈ 1, `> 1`, non-empty |
| `LoadTest` | true |
| `MonumentPriority` value | not a `PrefabPriority` name or `First` |
| any other key, or step member | always |

A value of the wrong JSON type is `invalid rustmapgen job: <pointer> must be ...`, also exit 2.

## Oracle

Whole `.map` files from rustmapgen 0.2.4 on 27148878 (its mod, `RUSTMAPGEN_GAME` a separate install)
against `generate` with the converted overrides, record by record (`worldgen-lab mapfile`): all
EXACT for `game-default` 1000/12345; Highest priorities, monument min world sizes, rail ring,
step count and relax 0.8 at 3000/31337; `First` ×2, 3 labs, road ring, jungle 0.8 and relax 1.25
at 2000/777. Relax 1.25 drives the labs into the relaxation ladder, which is what exposed the
monument stage's skipped `EnvironmentVolumeCheck` gate; the probe capture of that case is
`traces/27148878-2000-777-ovr-relax` (`worldgen-lab replay --order 101`).
