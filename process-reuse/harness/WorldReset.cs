using System;
using System.Collections.Generic;
using System.Globalization;
using System.Reflection;
using UnityEngine;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Returns global worldgen state to what WorldSetup.Awake left behind, so InitCoroutine can be
    /// driven a second time. Each step here answers a numbered blocker in ../README.md; that table
    /// is the canonical explanation and this file does not repeat it.
    ///
    /// Blocker 6 — the monument bundle unload and PrefabAttribute/GameManifest invalidation during
    /// teardown — is deliberately NOT handled. Generation reloads the monument scenes on its own,
    /// and whether it reloads them bit-identically is the question the A/B/A test asks.
    /// </summary>
    internal static class WorldReset
    {
        private static GameObject _terrainPrefab;
        private static FieldInfo _terrainField;
        private static FieldInfo _terrainMetaField;
        private static object _worldSetup;

        /// <summary>
        /// Captures the terrain prefab before the first run overwrites it with CreateTerrain's
        /// output. Must be called from the InitCoroutine prefix of run 0 — by the time the
        /// coroutine finishes, the original reference is gone (blocker 4).
        /// </summary>
        internal static void CaptureOriginals(object worldSetup)
        {
            _worldSetup = worldSetup;
            StageState.Capture(worldSetup);
            var type = worldSetup.GetType();
            _terrainField = type.GetField("terrain", BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
            _terrainMetaField = type.GetField("terrainMeta", BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);

            if (_terrainField == null)
            {
                Log.Warn("WorldSetup.terrain not found — re-runs will not regenerate terrain (blocker 4)");
                return;
            }

            var original = _terrainField.GetValue(worldSetup) as GameObject;
            if (original == null)
            {
                Log.Warn("WorldSetup.terrain is already null at capture — re-runs cannot regenerate terrain");
                return;
            }

            // Kept as our own inactive clone rather than a reference to the scene object: the
            // original "Terrain Generator" is destroyed during run 0 (observed: prefabAlive=False),
            // and suppressing that is not reliable because it does not go through GameManager.Destroy.
            // Inactive so Awake never runs — a second live SingletonComponent<TerrainGenerator> would
            // fight the real one. GetComponent and CreateTerrain both work on an inactive object.
            _terrainPrefab = UnityEngine.Object.Instantiate(original);
            _terrainPrefab.SetActive(false);
            _terrainPrefab.name = original.name + " (mapx spare)";
            UnityEngine.Object.DontDestroyOnLoad(_terrainPrefab);

            var generator = _terrainPrefab.GetComponent<TerrainGenerator>();
            Log.Info($"cloned terrain generator from '{original.name}' — " +
                     $"hasGenerator={generator != null} hasConfig={(generator != null && generator.config != null)}");
        }

        /// <summary>
        /// Reports the terrain singletons a re-run depends on. TerrainPlacementMap.PostSetup disposes
        /// its NativeArrays and zeroes res, so if Init/SetupComponents do not rebind and re-Setup a
        /// fresh component, the next run reads a disposed array — which surfaces far downstream as a
        /// NullReferenceException in GenerateRailLayout rather than anywhere near the cause.
        /// </summary>
        internal static void LogTerrainState(string when)
        {
            try
            {
                // The exact branch condition in InitCoroutine: `if ((bool)terrain)` then
                // `terrain.GetComponent<TerrainGenerator>()`. If either is false the whole terrain
                // setup — CreateTerrain, Init, SetupComponents — is skipped without any error.
                var terrain = _terrainField?.GetValue(_worldSetup) as GameObject;
                var alive = terrain != null;          // Unity's overload: false once destroyed
                var generator = alive ? terrain.GetComponent<TerrainGenerator>() : null;
                Log.Info($"terrain field {when}: name={(alive ? terrain.name : "<destroyed/null>")} " +
                         $"alive={alive} hasGenerator={generator != null} " +
                         $"prefabAlive={_terrainPrefab != null}");

                // GenerateHeight samples noise in world space, so a terrain that is positioned or
                // sized differently produces a different height map from the same seed — which then
                // cascades into splat, topology, alpha and every placement decision downstream.
                Log.Info($"terrain geometry {when}: pos={Vec(TerrainMeta.Position)} size={Vec(TerrainMeta.Size)} " +
                         $"heightRes={(TerrainMeta.HeightMap != null ? Private(TerrainMeta.HeightMap, "res") : "null")} " +
                         $"splatRes={(TerrainMeta.SplatMap != null ? Private(TerrainMeta.SplatMap, "res") : "null")} " +
                         $"spare={(_terrainPrefab != null ? Vec(_terrainPrefab.transform.position) : "<none>")}");
                Log.Info($"world state {when}: seed={World.Seed} salt={World.Salt} size={World.Size} " +
                         $"cached={World.Cached} procedural={World.Procedural} " +
                         $"lootAngle={TerrainMeta.LootAxisAngle:R} biomeAngle={TerrainMeta.BiomeAxisAngle:R}");
                LogWorldConfig(when);

                var placement = TerrainMeta.PlacementMap;
                if (placement == null)
                {
                    Log.Info($"terrain state {when}: PlacementMap=null");
                    return;
                }

                Log.Info($"terrain state {when}: PlacementMap id={placement.GetInstanceID()} " +
                         $"res={Private(placement, "res")} enabled={Private(placement, "isEnabled")} " +
                         $"srcCreated={NativeCreated(placement, "src")} dstCreated={NativeCreated(placement, "dst")} " +
                         $"terrainMetaId={(TerrainMeta.Data != null ? TerrainMeta.Data.GetInstanceID().ToString() : "null")}");
            }
            catch (Exception ex)
            {
                Log.Warn("terrain state " + when + " unreadable — " + ex.Message);
            }
        }

        /// <summary>
        /// WorldConfig feeds GenerateHeight directly (island intensity, tier and biome percentages).
        /// InitCoroutine rebuilds it per run via LoadScriptableConfigs, which reads ScriptableObjects
        /// that run 0's teardown may have unloaded — so a second run can silently get defaults.
        /// </summary>
        private static void LogWorldConfig(string when)
        {
            var config = World.Config;
            if (config == null)
            {
                Log.Info($"world config {when}: null");
                return;
            }

            var parts = new List<string>();
            foreach (var field in config.GetType().GetFields(BindingFlags.Instance | BindingFlags.Public))
            {
                object value;
                try { value = field.GetValue(config); } catch { value = "<unreadable>"; }
                parts.Add(field.Name + "=" + Format(value));
            }
            parts.Sort(StringComparer.Ordinal);
            Log.Info($"world config {when}: " + string.Join(" ", parts));
        }

        private static string Format(object value)
        {
            switch (value)
            {
                case null: return "null";
                case float f: return f.ToString("R", CultureInfo.InvariantCulture);
                case double d: return d.ToString("R", CultureInfo.InvariantCulture);
                case System.Collections.IEnumerable e when !(value is string):
                    var count = 0;
                    foreach (var _ in e) count++;
                    return "[" + count + "]";
                default: return Convert.ToString(value, CultureInfo.InvariantCulture);
            }
        }

        /// <summary>Round-trip components — a sub-metre terrain shift would move every noise sample.</summary>
        private static string Vec(Vector3 v) =>
            $"({v.x:R},{v.y:R},{v.z:R})";

        /// <summary>res and isEnabled live on TerrainMap&lt;T&gt; / TerrainPlacementMap as non-public.</summary>
        private static string Private(object instance, string name)
        {
            for (var type = instance.GetType(); type != null; type = type.BaseType)
            {
                var field = type.GetField(name, BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly);
                if (field != null) return Convert.ToString(field.GetValue(instance));
            }
            return "<missing>";
        }

        private static string NativeCreated(object instance, string name)
        {
            for (var type = instance.GetType(); type != null; type = type.BaseType)
            {
                var field = type.GetField(name, BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly);
                if (field == null) continue;

                var array = field.GetValue(instance);
                var created = array?.GetType().GetProperty("IsCreated", BindingFlags.Instance | BindingFlags.Public);
                return Convert.ToString(created?.GetValue(array) ?? "<no IsCreated>");
            }
            return "<missing>";
        }

        /// <summary>Resets world state and points World.Seed at the next candidate.</summary>
        internal static void Prepare(object worldSetup, uint seed, uint size)
        {
            // Blocker 2: constructed in Awake only, so run 2 would append to run 1's world.
            World.Serialization = new WorldSerialization();
            World.Cached = false;
            World.Checksum = string.Empty;   // blocker 5 — sticky, only assigned when empty
            World.Timestamp = 0;
            DestroySpawnedPrefabs();
            World.SpawnIndex = 0;
            World.LoadedFromSave = false;

            // Blocker 3: Clear() is only reached on the cached branch, so procedural runs accumulate.
            ClearPathLists();
            StageState.Reset();

            World.InitSeed(seed);
            World.InitSize(size);

            // Blocker 7: a cached .map on disk makes InitCoroutine load instead of generate, and the
            // run comes out identical for the wrong reason — the worst possible false GREEN.
            World.CleanupOldFiles();
            DeleteCachedMap();

            RestoreTerrain(worldSetup);
            World.ResetTiming();

            Log.Info($"reset for seed {seed} size {size}");
        }

        /// <summary>
        /// World.SpawnedPrefabs is a tracking dictionary, not ownership — clearing it leaves every
        /// monument, cliff and decor object from the previous run sitting in the scene, where the
        /// next run's placement checks collide with them. Observed as PlaceMonuments diverging while
        /// all 48 stages before it matched, with the prefab count rising 243 -> 319.
        /// </summary>
        private static void DestroySpawnedPrefabs()
        {
            var destroyed = 0;
            try
            {
                foreach (var category in World.SpawnedPrefabs)
                {
                    foreach (var instance in category.Value)
                    {
                        if (instance == null) continue;
                        UnityEngine.Object.DestroyImmediate(instance);
                        destroyed++;
                    }
                }
            }
            catch (Exception ex)
            {
                Log.Warn("destroying spawned prefabs failed — " + ex.Message);
            }

            World.SpawnedPrefabs.Clear();
            Log.Info($"destroyed {destroyed} spawned prefab instance(s) from the previous run");
        }

        /// <summary>
        /// Every list field, not TerrainPath.Clear(): that method clears only Roads, Rails, Rivers
        /// and Powerlines, leaving Monuments — which is exactly what PlaceMonuments scores candidate
        /// positions against — to carry over into the next run.
        /// </summary>
        private static void ClearPathLists()
        {
            var path = TerrainMeta.Path;
            if (path == null) return;

            var cleared = new List<string>();
            foreach (var field in path.GetType().GetFields(BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic))
            {
                try
                {
                    if (!(field.GetValue(path) is System.Collections.IList list) || list.Count == 0) continue;

                    cleared.Add(field.Name + "=" + list.Count + "/" + DestroyEntries(list) + "destroyed");
                    list.Clear();
                }
                catch (Exception ex)
                {
                    Log.Warn("could not clear TerrainPath." + field.Name + " — " + ex.Message);
                }
            }

            Log.Info("cleared TerrainPath lists: " + (cleared.Count > 0 ? string.Join(" ", cleared) : "<all already empty>"));
        }

        /// <summary>
        /// Destroys the objects a path list points at, not just the references. Monuments,
        /// Landmarks and DungeonBaseLinks are components on live GameObjects; emptying the list
        /// leaves them in the scene, where the next run's placement and volume checks still see
        /// them. Lists of plain data (PathList, Vector3) are left alone.
        /// </summary>
        private static int DestroyEntries(System.Collections.IList list)
        {
            var destroyed = 0;
            foreach (var entry in list)
            {
                try
                {
                    var target = entry as GameObject ?? (entry as Component)?.gameObject;
                    if (target == null) continue;

                    UnityEngine.Object.DestroyImmediate(target);
                    destroyed++;
                }
                catch (Exception ex)
                {
                    Log.Warn("could not destroy path entry — " + ex.Message);
                }
            }
            return destroyed;
        }

        /// <summary>
        /// Destroys the terrain the previous run created and restores the prefab reference, so
        /// CreateTerrain runs again. Without this the field holds a terrain with no TerrainGenerator,
        /// the branch is skipped, and the next run silently mutates the previous run's maps.
        /// </summary>
        private static void RestoreTerrain(object worldSetup)
        {
            if (_terrainField == null) return;
            if (_terrainPrefab == null)
            {
                // Silently returning here is what made blocker 8 surface 40 stages downstream as an
                // NRE in GenerateRailLayout instead of at its cause.
                Log.Warn("no terrain generator spare — terrain setup will be skipped and the run will "
                         + "fail far downstream in TerrainPlacementMap (blocker 8)");
                return;
            }

            var current = _terrainField.GetValue(worldSetup) as GameObject;
            if (current != null && current != _terrainPrefab) UnityEngine.Object.DestroyImmediate(current);

            // Re-cloned every run: the spare is destroyed by the same teardown that kills the
            // original, so handing out the same one twice would leave run 3 with nothing. Observed
            // as spare=<none> in the run-1 diagnostic.
            var spare = UnityEngine.Object.Instantiate(_terrainPrefab);
            spare.SetActive(false);
            spare.name = _terrainPrefab.name;
            UnityEngine.Object.DontDestroyOnLoad(spare);

            _terrainField.SetValue(worldSetup, spare);
            _terrainMetaField?.SetValue(worldSetup, null);
        }

        private static void DeleteCachedMap()
        {
            try
            {
                var path = World.MapFolderName + "/" + World.MapFileName;
                if (System.IO.File.Exists(path))
                {
                    System.IO.File.Delete(path);
                    Log.Info("deleted cached map " + path);
                }
            }
            catch (Exception ex)
            {
                // Not fatal on its own, but World.Cached would then short-circuit the next run.
                Log.Warn("could not delete cached map — " + ex.Message);
            }
        }
    }
}
