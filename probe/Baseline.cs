using System;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The expected OUTPUT of a port, captured in the same boot as the inputs.
    ///
    /// Hooked on WorldSerialization.Save because that is the unambiguous "generation finished"
    /// point. The layer bytes are read from World.Serialization in memory, so nothing here
    /// depends on the LZ4/protobuf .map container format.
    /// </summary>
    internal static class Baseline
    {
        private static bool _done;
        private static bool _config;

        internal static void Patch(Harmony harmony)
        {
            var target = typeof(WorldSerialization).GetMethod("Save",
                BindingFlags.Instance | BindingFlags.Public, null, new[] { typeof(string) }, null);

            if (target == null) { Trace.Warn("WorldSerialization::Save(string) not found — no baseline"); return; }

            harmony.Patch(target, new HarmonyMethod(
                typeof(Baseline).GetMethod(nameof(SavePrefix), BindingFlags.Static | BindingFlags.NonPublic)));
        }

        private static void SavePrefix(WorldSerialization __instance)
        {
            if (_done) return;
            _done = true;

            try { Dump(__instance); }
            catch (Exception ex) { Trace.Warn("baseline dump failed — " + ex); }
        }

        /// <summary>
        /// world.json at the first stage instead of only at Save. It is pure configuration —
        /// World.Seed/Salt/Size, fixed before order 1 — and writing it only from the Save prefix
        /// meant every capture that stops short (-StopAfterOrder, a Mountains profile, -ProcObj)
        /// carried none of it. That is not a small loss: `assetrules::world_seed` reads world.json
        /// for World.Seed, and without it the cliff and decor placers refuse to run at all.
        ///
        /// WORLD.JSON ONLY, deliberately. The first version wrote statics.json here too and that
        /// capture hung — the server generated, saved and logged every artefact while the run
        /// directory held five files with none of them. Statics() reflects over the static fields
        /// of ~90 stage types, which at the first stage prefix is early enough to perturb lazy
        /// initialisation the game has not done yet. Save still writes statics.json for every
        /// capture that reaches it.
        ///
        /// Idempotent; Save writes world.json again along with the layers and prefabs only it sees.
        /// </summary>
        internal static void EnsureConfig()
        {
            if (_config) return;
            _config = true;
            try { Trace.WriteJson("world.json", World()); }
            catch (Exception ex) { Trace.Warn("early world.json failed — " + ex); }
        }

        private static void Dump(WorldSerialization serialization)
        {
            Trace.WriteJson("world.json", World());
            Trace.WriteJson("statics.json", Statics());

            var data = serialization?.world;
            if (data == null) { Trace.Warn("WorldSerialization.world was null — no layers or prefabs"); return; }

            var layers = new List<object>();
            foreach (var map in data.maps)
            {
                Trace.WriteBytes("layers/" + map.name + ".bin", map.data);
                layers.Add(new Dictionary<string, object> { { "name", map.name }, { "bytes", map.data.Length } });
            }
            Trace.WriteJson("layers.json", layers);
            Trace.Log("wrote " + layers.Count + " layers");

            // Walked field-by-field, not handed to Newtonsoft: these are ProtoBuf types whose data
            // members it does not see, and it silently emitted {"ShouldPool":false} per record.
            var prefabs = new List<object>();
            foreach (var prefab in data.prefabs) prefabs.Add(FieldWalker.Record(prefab));
            Trace.WriteJson("prefabs.json", prefabs);

            var paths = new List<object>();
            foreach (var path in data.paths) paths.Add(FieldWalker.Record(path));
            Trace.WriteJson("paths.json", paths);

            Trace.Log("wrote " + prefabs.Count + " prefabs, " + paths.Count + " paths");

            MonumentDump.Finish();
            Overrides.Flush();

            Trace.Finish();
        }

        private static Dictionary<string, object> World()
        {
            var result = new Dictionary<string, object>();

            Add(result, "seed", () => global::World.Seed);
            Add(result, "salt", () => global::World.Salt);
            Add(result, "size", () => global::World.Size);
            // Non-public: these two name the seed/salt the way the game does internally, which is
            // a hint at the derivation a port has to reproduce.
            Add(result, "seedIdentifier", () => Invoke("SeedIdentifier"));
            Add(result, "saltIdentifier", () => Invoke("SaltIdentifier"));
            Add(result, "mapFileName", () => global::World.MapFileName);
            Add(result, "checksum", () => global::World.Checksum);
            Add(result, "procedural", () => global::World.Procedural);
            Add(result, "cached", () => global::World.Cached);
            Add(result, "loadedFromSave", () => global::World.LoadedFromSave);
            Add(result, "serializationVersion", () => WorldSerialization.CurrentVersion);
            Add(result, "biomeAxisAngle", () => TerrainMeta.BiomeAxisAngle);
            Add(result, "config", () => FieldWalker.Instances(global::World.Config));
            // The readback above is the proof a config applied: WorldConfig logs a bad file and carries on.
            Add(result, "configFile", () => ConVar.World.configFile);
            Add(result, "configString", () => ConVar.World.configString);
            Add(result, "overrides", Overrides.Summary);
            Add(result, "custom", () => !string.IsNullOrEmpty(ConVar.World.configFile)
                || !string.IsNullOrEmpty(ConVar.World.configString) || Overrides.Active);
            Add(result, "spawnTimings", () => SpawnTimings());

            return result;
        }

        private static object Invoke(string name) =>
            typeof(global::World)
                .GetMethod(name, BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic)
                ?.Invoke(null, null);

        private static object SpawnTimings()
        {
            var timings = new List<object>();
            // Shallow: SpawnTiming holds a Prefab, and following it walks the asset graph.
            foreach (var timing in global::World.GetSpawnTimings())
                timings.Add(FieldWalker.Shallow(timing));
            return timings;
        }

        /// <summary>
        /// Statics are dumped here rather than at load: a class-level constant set by a static
        /// initializer does not exist until the type is first touched, which is during generation.
        /// </summary>
        private static Dictionary<string, object> Statics()
        {
            var result = new Dictionary<string, object>();
            foreach (var type in StagePatches.StageTypes)
            {
                try
                {
                    var fields = FieldWalker.Statics(type);
                    if (fields.Count > 0) result[type.FullName] = fields;
                }
                catch (Exception ex)
                {
                    result[type.FullName] = new Dictionary<string, object> { { "$error", ex.GetType().Name } };
                }
            }
            return result;
        }

        private static void Add(Dictionary<string, object> target, string key, Func<object> read)
        {
            try { target[key] = read(); }
            catch (Exception ex) { target[key] = "<" + ex.GetType().Name + ">"; }
        }
    }
}
