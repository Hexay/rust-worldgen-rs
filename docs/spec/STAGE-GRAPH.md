# The stage graph

`#` is the row index, **not** the `order` that `--order`, `snapshots/<order>-<Stage>/` and
PORT-SPEC §6 step 4 use. `order` is a running record counter, so `order = 2 * # + 1` for the `stage`
record (`2 * #` is its `shouldRun`) only until a row emits a second `stage` record — canyon is `#6`
at order 13, erosion `#10` at 21, lighthouse `#74` at order 149 @1000 but 150 @4500 (shouldRun 148
and 149). Getting this wrong replays a neighbouring stage against the right-looking snapshot.

Two rows are a single component that emits **two** `stage` records: the subclass overrides `Process`
and calls `base`, so the trace holds one record declared on the subclass (the outer, whole-call
time) and one on `PlaceDecorUniform` (the base call). Each such extra record shifts every later
`order` by one, and whether the base call fires is size-dependent:

| size | `2 * # + 1` holds | `+1` from | `+2` from |
|---|---|---|---|
| 1000 | `#0`–`#82` (`#40` emits one record only) | `#83` | — |
| 4500 | `#0`–`#40` | `#41`–`#82` | `#83` |

Read the order off `traces/<run>/stages.jsonl` rather than deriving it; the arithmetic is a sanity
check, not the source of truth.

The stage **count** is build-dependent: build-286 traces have 90 rows, 25675327 91
(`PlaceWaterTreatmentPipes` added), 27148878 92 (`#80 GenerateRailLift` added, order 161 @1000).
Any doc pinning a stage count is pinning one build. Row numbers below are 27148878's; the orders
quoted in the notes after the table are 25675327's, two lower from `#80` on. The 4500 row of the
table above is inferred for 27148878 — no 4500 capture of that build exists yet.

Timings are the `ms` fields of `traces/*/stages.jsonl` and are indicative only — they move with the
build and the machine, and are not re-measured every wipe. For the two double-`Process` rows the
figure is the base call; the outer record is given in the row.

| # | stage class | Description | ResourceFolder | ms@1000 | ms@4500 |
|--:|---|---|---|--:|--:|
| 0 | ProcessProceduralObjects | Procedural Objects |  | 1.2 | 1.1 |
| 1 | GenerateHeight | Height Map |  | 48.8 | 1062.2 |
| 2 | GenerateBiome | Biome Map |  | 7.7 | 107.2 |
| 3 | GenerateTopology | Topology Map |  | 22.7 | 176.0 |
| 4 | GenerateSplat | Splat Map |  | 4.9 | 59.1 |
| 5 | PlaceMonuments | Mountains | mountain | 1.9 | 1.9 |
| 6 | PlaceMonuments | Canyons | unique_environment/canyon | 0.1 | 210.0 |
| 7 | PlaceMonuments | Jungle Swamps | unique_environment/jungle | 29.0 | 35.6 |
| 8 | PlaceMonuments | Lakes | unique_environment/lake | 0.1 | 290.1 |
| 9 | PlaceMonuments | Oasis | unique_environment/oasis | 0.1 | 295.8 |
| 10 | GenerateErosion | Terrain Erosion |  | 3436.4 | 65183.6 |
| 11 | GenerateRiverLayout | River Layout |  | 0.3 | 7361.7 |
| 12 | GenerateRiverTopology | River Topology |  | 8.1 | 76.9 |
| 13 | GenerateRiverTerrain | River Terrain |  | 0.0 | 993.9 |
| 14 | GenerateRiverTexture | River Texture |  | 0.0 | 39.9 |
| 15 | GenerateRiverMeshes | River Meshes |  | 0.5 | 20.7 |
| 16 | PlaceRiverObjects | River Objects |  | 0.2 | 57.9 |
| 17 | PlaceMonuments | Harbors | monument/harbor | 1576.8 | 943.9 |
| 18 | PlaceMonuments | Fishing Villages | monument/fishing_village | 592.5 | 449.7 |
| 19 | PlaceMonuments | Desert Military | monument/military_bases | 56.8 | 42.5 |
| 20 | PlaceMonuments | Arctic Bases | monument/arctic_bases | 17.1 | 73.8 |
| 21 | PlaceMonuments | Main Monuments | monument/xlarge,monument/large,monument/medium,monument/small | 435.5 | 8872.7 |
| 22 | PlaceMonuments | Tunnel Entrances | tunnel-entrance | 103.2 | 2176.1 |
| 23 | GenerateRailRing | Rail Ring |  | 0.0 | 2276.8 |
| 24 | GenerateDungeonGrid | Tunnels |  | 455.1 | 2678.0 |
| 25 | GenerateRailLayout | Rail Layout |  | 30.1 | 9940.4 |
| 26 | GenerateRailBranching | Rail Branching |  | 26.9 | 1729.9 |
| 27 | GenerateRailSiding | Rail Siding |  | 26.0 | 472.4 |
| 28 | GenerateRailTerrain | Rail Terrain |  | 0.1 | 8819.2 |
| 29 | PlaceMonuments | Tiny Monuments | monument/tiny | 139.4 | 1076.7 |
| 30 | PlaceMonuments | Jungle Ruins | monument/jungle_ruins | 41.3 | 405.1 |
| 31 | PlaceMonuments | Swamps | monument/swamp | 41.9 | 765.6 |
| 32 | PlaceMonuments | Ice Lakes | monument/ice_lakes | 115.8 | 1206.4 |
| 33 | GenerateRoadRing | Road Ring |  | 0.1 | 2155.2 |
| 34 | GenerateRoadLayout | Road Layout |  | 28.7 | 1242.7 |
| 35 | GenerateRoadLayout | Trail Layout |  | 17.3 | 3781.7 |
| 36 | PlaceMonumentsRoadside | Road Monuments | monument/roadside | 40.9 | 1664.5 |
| 37 | GenerateRoadTopology | Road Topology |  | 5.7 | 103.6 |
| 38 | GenerateRailTopology | Rail Topology |  | 2.8 | 72.5 |
| 39 | GenerateRoadTerrain | Road Terrain |  | 25.6 | 4041.3 |
| 40 | PlaceWaterTreatmentPipes | Procedural Component | monument/maintainables | 1.4 | 25.2 |
| 41 | GenerateRoadTexture | Road Texture |  | 2.5 | 67.2 |
| 42 | GenerateRailTexture | Rail Texture |  | 0.0 | 37.8 |
| 43 | PlaceRoadObjects | Road Substations |  | 21.1 | 116.1 |
| 44 | GeneratePowerlineLayout | Power Line Layout |  | 14.8 | 6336.5 |
| 45 | GeneratePowerlineTopology | Power Line Topology |  | 0.0 | 0.0 |
| 46 | PlacePowerlineObjects | Power Line Substations |  | 0.1 | 184.1 |
| 47 | PlaceRoadObjects | Telephone Poles |  | 6.8 | 87.7 |
| 48 | PlacePowerlineObjects | Transmission Towers |  | 0.1 | 68.9 |
| 49 | PlaceMonuments | Caves | monument/cave | 185.3 | 1453.7 |
| 50 | PlaceMonuments | Underwater Labs | monument/underwater_lab | 7.7 | 9.8 |
| 51 | GenerateDungeonBase | Underwater Labs |  | 4872.5 | 1641.1 |
| 52 | GenerateOceanTopology | Ocean Topology |  | 53.2 | 416.6 |
| 53 | GenerateCliffTopology | Cliff Topology |  | 14.8 | 232.4 |
| 54 | PlaceCliffs | Coastal Cliffs | decor/cliff_coastal | 53.3 | 8166.5 |
| 55 | PlaceCliffs | Coastal Cliffs Small | decor/cliff_coastal | 16.5 | 790.5 |
| 56 | PlaceCliffsUniform | Cliffs Hills | decor/cliff_hills | 1807.3 | 39884.8 |
| 57 | PlaceCliffsUniform | Cliffs Hills Small | decor/hill_cliffs_small | 2353.9 | 52223.1 |
| 58 | PlaceDecorUniform | Cliffs Jutting | decor/cliff_jutting | 4.8 | 59.9 |
| 59 | PlaceDecorUniform | Cliffs Jutting Arctic | decor/cliff_jutting_arctic | 5.0 | 40.5 |
| 60 | PlaceDecorUniform | Coastal Rocks Large Arctic | decor/coastal_rocks_large_arctic | 62.4 | 195.0 |
| 61 | PlaceDecorUniform | Coastal Rocks Large | decor/coastal_rocks_large | 98.6 | 242.2 |
| 62 | PlaceDecorUniform | Coastal Rocks | decor/coastal_rocks | 1604.3 | 15934.5 |
| 63 | PlaceDecorWhiteNoise | Rock Formations | decor/v3_rock_formations_large | 7.7 | 115.2 |
| 64 | PlaceDecorWhiteNoise | Rock Formations Arctic | decor/v3_rock_formations_large | 4.8 | 40.8 |
| 65 | PlaceDecorWhiteNoise | Medium Rock Formations | decor/v3_rock_formations | 3.6 | 30.0 |
| 66 | PlaceDecorValueNoise | Arid Rock Formations | decor/v3_arid_rock_formations | 5.1 | 26.3 |
| 67 | PlaceDecorUniform | Shore Ice | decor/v3_shore_ice | 4.9 | 31.5 |
| 68 | PlaceDecorValueNoise | Small Rock Formations Arctic | decor/v3_rock_formations_small | 12.1 | 440.8 |
| 69 | PlaceDecorValueNoise | Small Rock Formations Arid | decor/v3_rock_formations_small | 10.1 | 342.8 |
| 70 | PlaceDecorValueNoise | Small Rock Formations Jungle | decor/v3_rock_formations_small | 9.8 | 341.4 |
| 71 | PlaceDecorUniform | River Rocks | decor/v3_rock_formations_river | 4.7 | 50.9 |
| 72 | GenerateErosionSplat | Terrain Erosion splatting |  | 41.3 | 1774.9 |
| 73 | PlaceMonumentsOffshore | Offshore Monuments | monument/offshore | 116.4 | 94.7 |
| 74 | PlaceMonuments | Lighthouses | monument/lighthouse | 627.1 | 29.2 |
| 75 | PlaceDecorWhiteNoise | Icebergs | decor/iceberg | 3.7 | 24.5 |
| 76 | PlaceDecorUniform | Icesheets | decor/v3_ice_sheets | 31.4 | 545.2 |
| 77 | PlaceRoadObjects | Road Objects |  | 11.7 | 147.0 |
| 78 | PlaceDecorUniform | Roadside Wrecks | decor/v3_road_vehicles | 2.8 | 4.6 |
| 79 | PlaceDecorUniform | Roadside Wrecks | decor/v3_road_vehicles_snow | 2.6 | 4.3 |
| 80 | GenerateRailLift | Rail Lift |  | 44.9 | — |
| 81 | GenerateTerrainMesh | Terrain Mesh |  | 52.4 | 840.9 |
| 82 | PlaceJungleVines | Place Vine Trees | resource/vine_swinging | 3.0 | 50.4 |
| 83 | GenerateRailMeshes | Rail Meshes |  | 0.1 | 3635.6 |
| 84 | GenerateRoadMeshes | Road Meshes |  | 14.6 | 125.0 |
| 85 | GenerateWireMeshes | Wire Meshes |  | 3.4 | 19.4 |
| 86 | ProcessProceduralObjects | Procedural Objects |  | 40.3 | 2758.9 |
| 87 | GenerateOceanTopology | Ocean Topology |  | 54.4 | 409.2 |
| 88 | GenerateCliffTopology | Cliff Topology |  | 16.3 | 243.5 |
| 89 | GenerateClutterTopology | Clutter Topology |  | 2.8 | 34.1 |
| 90 | GenerateTextures | Terrain Textures |  | 2.2 | 117.5 |
| 91 | CollateTrainTracks | Train Track Collation |  | 69.2 | 2950.0 |

`#80 GenerateRailLift` (27148878+) lifts rail nodes the terrain pokes through and raises
embankments under lifted or floating track (`stages/rail/lift.rs`). It writes height and the rail
paths; at size 1000 there are no rails and it is an identity boundary.

The two double-`Process` rows:

- `#40 PlaceWaterTreatmentPipes` — one record at size 1000 (base does not fire); at 4500 orders
  81 (self, 300.5 ms outer) and 82 (`PlaceDecorUniform`, 25.2 ms).
- `#82 PlaceJungleVines` — two records at both sizes; the self record is the outer time.

`#86 ProcessProceduralObjects` (order 172 @1000, 173 @4500) is the deferred sink for the mesh
stages: `#15/#81/#83/#84/#85` attach `AddToHeightMap`/`AddToWaterMap`/`AddToAlphaMap` components
whose effects all land at that one order, so no snapshot boundary can score those stages'
*component* effects individually. `layers.json` records layer name and byte count only — it looks
like it could score `World.AddMap` and cannot.

**Corrected 2026-09-02.** That does not make all five unscorable. `#81 GenerateTerrainMesh` writes
the `.map`'s seventh layer directly, at its own order (161 @1000, 162 @4500), via
`World.AddMap("terrain", …)` — it is ported and exact, and the *timing* is the content: it takes the
height map before the road/rail bake, where `#90 GenerateTextures` takes it after. The other four
mutate nothing a `.map` contains and are out of scope; see PORT-STATUS §F.
