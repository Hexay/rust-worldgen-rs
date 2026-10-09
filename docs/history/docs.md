> **Superseded by [PORT-SPEC.md](../spec/PORT-SPEC.md)**, which was measured on a live server rather than
> read off the DLL. Three claims below are wrong and are kept only so the corrections have context:
> the stage list at "height/biome" (`ApplyHeight`/`ApplyBiome`/`ApplySplat`/`ApplyTopology` do not
> exist on build 286 — they are `Generate*`, and `GenerateErosion` is missing entirely); the
> execution order, which is scene data and is not the DLL's declaration order; and `.env` holding
> `RUST_MANAGED_DIR`, which it does not.

 Your local server

  C:\steamcmd\steamapps\common\rust_dedicated\ — build 286, Unity 6000.3.15.

  ┌───────────────────────────────┬────────────────────────────────────────────────────────────────────────────────────────────────┐
  │             What              │                                             Where                                              │
  ├───────────────────────────────┼────────────────────────────────────────────────────────────────────────────────────────────────┤
  │ Executable                    │ RustDedicated.exe                                                                              │
  ├───────────────────────────────┼────────────────────────────────────────────────────────────────────────────────────────────────┤
  │ Managed assemblies (the code) │ RustDedicated_Data\Managed\ — Assembly-CSharp.dll is where worldgen lives                      │
  ├───────────────────────────────┼────────────────────────────────────────────────────────────────────────────────────────────────┤
  │ Spike probe                   │ a Harmony mod + probe-targets.txt, output in HarmonyMods\spike\                                │
  ├───────────────────────────────┼────────────────────────────────────────────────────────────────────────────────────────────────┤
  │ Identities                    │ server\dev\ (last used), server\spike\, server\my_server_identity\                             │
  ├───────────────────────────────┼────────────────────────────────────────────────────────────────────────────────────────────────┤
  │ Live convars                  │ server\dev\cfg\serverauto.cfg (written by the game, don't hand-edit while running)             │
  ├───────────────────────────────┼────────────────────────────────────────────────────────────────────────────────────────────────┤
  │ Logs                          │ server.log (game), probe.log                                                                   │
  ├───────────────────────────────┼────────────────────────────────────────────────────────────────────────────────────────────────┤
  │ Generated world               │ server\dev\proceduralmap.1000.12345.286.map (1.5 MB terrain) + .sav rolling entity saves       │
  └───────────────────────────────┴────────────────────────────────────────────────────────────────────────────────────────────────┘

  Repo side: RUST_MANAGED_DIR in .env, referenced by plugin/build/GameAssemblies.props:11. Launch line is documented at
  plugin/README.md:361 — seed 12345, worldsize 1000, identity spike.

  Tracing world generation

  The pipeline ran in your log at server.log:146:
  Generating procedural map of size 1000 with seed 12345
  [3.0s] Spawning World
  Generated ocean patrol path with node count: 87   → [1.6s] Ocean Patrol Paths
  Spawning 33 entities from map / 993 from save
  [Rust.MapCache] Map uploaded to backend: https://files.facepunch.com/rust/maps/...

  Entry points in Assembly-CSharp.dll:

  - WorldSetup — the driver. Awake() → InitCoroutine(CancellationToken) is the whole boot: decide cached vs generate vs DownloadWorld(),
  then run the stages. Its List<ProceduralObject> ProceduralObjects / List<MonumentNode> MonumentNodes fields hold the stage list — the
  order is scene data, not code, so decompiling alone won't give you the sequence; the log timings are your ordering ground truth.
  - World (all static) — Seed, Salt, Size, Procedural, Cached, LoadedFromSave, Serialization, MapFileName, plus SpawnedPrefabs and
  spawnTimings (that's what prints [3.0s] Spawning World).
  - TerrainMeta (all static) — the generated layers: HeightMap, BiomeMap, TopologyMap, SplatMap, AlphaMap, WaterMap-ish via ApplyWater,
  PlacementMap, DistanceMap, Path.
  - ProceduralComponent — base class for every stage (Mode, Disabled, RunOnCache, MapCreatorCategory).

  The concrete stages, pulled from the DLL — roughly the real execution order:

  height/biome   ApplyHeight ApplyBiome ApplySplat ApplyTopology ApplyWater
  layout         GenerateRiverLayout GenerateRoadLayout GenerateRoadRing
                 GenerateRailLayout GenerateRailRing GenerateRailBranching
                 GenerateRailSiding GeneratePowerlineLayout
  monuments      PlaceMonuments PlaceMonument PlaceMonumentsRoadside
                 PlaceMonumentsRailside PlaceMonumentsOffshore
  carve terrain  GenerateRiverTerrain GenerateRoadTerrain GenerateRailTerrain
  meshes/tex     GenerateTerrainMesh GenerateRiverMeshes GenerateRoadMeshes
                 GenerateRailMeshes *Texture, SpawnBridge
  topology       GenerateCliffTopology GenerateDecorTopology GenerateOceanTopology
                 GenerateRiver/Road/Rail/PowerlineTopology GenerateCliffSplat
  objects        PlaceCliffs PlaceCliffsUniform PlaceCliffParameters
                 PlaceDecorUniform PlaceDecorValueNoise PlaceDecorWhiteNoise
                 PlaceRiverObjects PlaceRoadObjects PlacePowerlineObjects
  filters        ApplyTerrainFilters ApplyTerrainChecks ApplyTerrainModifiers
                 ApplyTerrainPlacements ApplyTerrainAnchors ApplyWaterChecks
                 ApplyDecorComponents[ScaleOnly]
  post           GenerateIslandNavMeshes GenerateIslandSpawnPoints
                 GenerateOceanPatrolPath SpawnRoadDrivingBradley

  Two ways to actually trace it:

  1. Offline, no boot — task plugin:survey -- WorldSetup GenerateRiverLayout --methods (needs RUST_MANAGED_DIR exported; your .env has it
  but the Taskfile's dotenv only picks it up through task, which is why a bare dotnet run fell back to C:\rustds).
  2. In-process — add stage names to plugin/spike/probe-targets.txt and task spike:deploy; the probe patches them and dumps real
  signatures to HarmonyMods\spike\survey.md plus call counts. That's the mechanism already built for exactly this.

  For reading the generated output rather than the generator, WorldSerialization is the .map format reader.

  Note: your global ilspycmd (8.2.0) was installed but broken — it wants a .NET 6/7 runtime and you only have 8.0/9.0.
  `dotnet tool update -g ilspycmd` does NOT fix it: the current package (10.1.1.8388) is malformed and fails with
  "Settings file 'DotnetToolSettings.xml' was not found in the package". Pin a working release instead:

      dotnet tool uninstall -g ilspycmd
      dotnet tool install -g ilspycmd --version 9.0.0.7889

  9.0.0.7889 targets net8.0 and runs fine on your 8.0/9.0 runtimes. Verified working — used it to decompile
  Rust.World.dll, Rust.Data.dll and LZ4.dll for the .map format (see viewer/docs/format.md).