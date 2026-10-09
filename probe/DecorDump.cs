using System;
using System.Collections.Generic;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Per-prefab placement metadata for the cliff and decor placers — the one input a port of them
    /// does not already have.
    ///
    /// `traces/1000-12345-all2` already holds every map these stages read, at every stage boundary.
    /// What it does not hold is the prefabs: <see cref="MonumentDump"/> loads `monument/*` only, so
    /// 39% of a 4500 run has snapshots on both sides and nothing to place. This closes that, and it
    /// is the same trick — the runtime has already resolved the component graph the asset bundles
    /// encode, so read it there rather than rebuilding it offline.
    ///
    /// The five differences from the monument dump, all forced by the classes being ported:
    ///
    /// - `Prefab.Load(string, ...)`, not `Load&lt;MonumentInfo&gt;`. Decor prefabs carry no
    ///   MonumentInfo, and the generic overload returns an array with none of them in it.
    /// - Placers are discovered by *having a ResourceFolder*, not by name, so a class nobody has
    ///   read yet still gets dumped. The three monument placers are excluded by name because
    ///   MonumentDump already covers them and writes a richer record.
    /// - `PlaceCliffParameters` overrides seven of PlaceCliffs' own fields per prefab, and a port
    ///   that reads the stage fields alone is wrong for every prefab that carries one.
    /// - `DecorSocketMale`/`DecorSocketFemale` are what PlaceCliffs chains on: `Place&lt;&gt;` reads
    ///   `worldPosition` off both to compute the child's position from the parent's.
    /// - No `pathConnects`, `monumentInfo` or `dungeonEntrance` — decor reaches none of them.
    ///
    /// MAPX_DECOR_DUMP=1 enables it; output is decor.json. MAPX_DECOR_FOLDER scopes which folders
    /// pay for their rule arrays (see the note on the attribute warmup below); unset means all,
    /// which is the point of the survey and is why it belongs on a size-1000 run.
    /// </summary>
    internal static class DecorDump
    {
        /// The placers MonumentDump owns. Excluded rather than merged: their records carry
        /// monumentInfo and pathConnects, and a port reads the two files for different reasons.
        private static readonly HashSet<string> MonumentPlacers = new HashSet<string>(StringComparer.Ordinal)
        {
            "PlaceMonuments", "PlaceMonumentsRoadside", "PlaceMonumentsOffshore",
        };

        private static readonly List<object> _prefabs = new List<object>();
        private static readonly HashSet<uint> _seen = new HashSet<uint>();
        private static bool _enabled;
        private static int _written = -1;
        /// null means "every folder pays for its rules"; otherwise only the listed ones do.
        private static StageScope _rulesScope;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_DECOR_DUMP");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;
            if (!PrefabRules.Init()) return;

            var folders = Environment.GetEnvironmentVariable("MAPX_DECOR_FOLDER");
            _rulesScope = string.IsNullOrEmpty(folders) ? null : new StageScope(folders, folders);

            var prefix = new HarmonyMethod(AccessTools.Method(typeof(DecorDump), nameof(Prefix)));
            var patched = 0;
            foreach (var type in StagePatches.StageTypes)
            {
                if (MonumentPlacers.Contains(type.Name)) continue;
                if (AccessTools.Field(type, "ResourceFolder") == null) continue;

                var process = AccessTools.Method(type, "Process", new[] { typeof(uint) });
                if (process == null) continue;
                try
                {
                    harmony.Patch(process, prefix);
                    patched++;
                }
                catch (Exception ex) { Trace.Warn("decor dump: cannot patch " + type.Name + " — " + ex.Message); }
            }
            if (patched == 0) { Trace.Warn("decor dump: no placer with a ResourceFolder was patched"); return; }

            _enabled = true;
            Trace.Log("decor dump: enabled (" + patched + " placers, rules for "
                + (_rulesScope == null ? "every folder" : _rulesScope.Describe()) + ")");
        }

        /// Loads the stage's own folder and dumps it. Prefab.Load caches and draws no randomness,
        /// so calling it here changes neither the seed stream nor the stage's own load.
        private static void Prefix(object __instance)
        {
            if (!_enabled || __instance == null) return;
            var resourceFolder = AccessTools.Field(__instance.GetType(), "ResourceFolder")?.GetValue(__instance) as string;

            foreach (var raw in (resourceFolder ?? string.Empty).Split(','))
            {
                var folder = raw.Trim();
                if (folder.Length == 0) continue;
                var path = "assets/bundled/prefabs/autospawn/" + folder + "/";
                // The rules cost an attribute-library warmup per prefab — seconds each — so a
                // scoped run keeps ids, transforms and priorities (free) for everything and pays
                // only for the folder under study.
                var rules = _rulesScope == null || _rulesScope.Wants(folder);
                try
                {
                    var loaded = Prefab.Load(path, null, null, true, true);
                    if (loaded == null) continue;
                    // A folder may load the same prefab id several times, and each copy gets its own
                    // place in the array the placer walks. Deduping by id below would erase that.
                    var multiplicity = new Dictionary<uint, int>();
                    foreach (var item in loaded)
                    {
                        var id = item?.ID ?? 0u;
                        multiplicity[id] = multiplicity.TryGetValue(id, out var seen) ? seen + 1 : 1;
                    }
                    foreach (var item in loaded)
                        Capture(path, item, rules, multiplicity[item?.ID ?? 0u]);
                }
                catch (Exception e) { Trace.Warn("decor dump: " + path + " — " + e.Message); }
            }
            // Flushed per stage, not once at the end: the cliff and decor stages are the last
            // minutes of a run and the ones most likely to be cut short.
            Finish();
        }

        internal static void Finish()
        {
            if (!_enabled) return;
            Trace.WriteJson("decor.json", _prefabs);
            if (_prefabs.Count != _written) Trace.Log("decor dump: wrote " + _prefabs.Count + " prefabs");
            _written = _prefabs.Count;
        }

        private static void Capture(string loadedFrom, Prefab prefab, bool rules, int count)
        {
            try
            {
                if (prefab == null || !_seen.Add(prefab.ID)) return;

                var record = PrefabRules.Identity(prefab, loadedFrom, count);
                foreach (var pair in PrefabRules.RuleTypes)
                    record[pair.Item1] = rules ? PrefabRules.Attributes(prefab, pair.Item2) : null;

                // PlaceCliffs reads these three with Attribute.Find, one each. The sockets also
                // decide the *arrays*: array2 is the prefabs carrying both, array3 male, array4
                // female, so a port cannot even build its candidate lists without them.
                record["placeCliffParameters"] = rules ? PrefabRules.Attribute(prefab, typeof(PlaceCliffParameters)) : null;
                record["decorSocketMale"] = rules ? PrefabRules.Attribute(prefab, typeof(DecorSocketMale)) : null;
                record["decorSocketFemale"] = rules ? PrefabRules.Attribute(prefab, typeof(DecorSocketFemale)) : null;

                var go = prefab.Object;
                record["environmentVolumes"] = PrefabRules.EnvironmentVolumes(go);
                record["waterBody"] = PrefabRules.WaterBodyOf(go);

                _prefabs.Add(record);
            }
            catch (Exception e) { Trace.Warn("decor dump: " + e.Message); }
        }
    }
}
