using System;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Per-prefab placement rules for EVERY prefab the run loads, not just the ones a monument
    /// placer names.
    ///
    /// MonumentDump answers for `PlaceMonuments`/`Roadside`/`Offshore` by loading their own
    /// ResourceFolders. Everything else that spawns a prefab — the ten Place*Objects /
    /// PlaceDecorUniform instances, the dungeon folders — writes terrain through the same
    /// TerrainModifier/TerrainPlacement attributes and appears in no capture at all. Both lanes hit
    /// that wall independently; this closes it once.
    ///
    /// Hooked on the `Prefab` constructor rather than on `Prefab.Load`, because Load has eight
    /// overloads and half of them are generic — and patching a generic instantiation is what once
    /// handed GenerateDungeonGrid an array of the wrong element type. Every overload bottoms out in
    /// `new Prefab(name, object, manager, attribute)` (and `Prefab&lt;T&gt;` derives from it), so one
    /// non-generic target sees them all. The folder listings come from `FindPrefabNames`, which both
    /// the generic and non-generic Load call, and which is where `useProbabilities` expands an entry
    /// by its PrefabParameters.Count — the multiplicity `GetRandom(ref seed)` indexes over.
    ///
    /// MAPX_ASSET_RULES enables it, off by default: `*` for every prefab, or a comma-separated list
    /// of substrings matched against the asset path. Each id is dumped once — dedup is the whole
    /// affordability argument, since the constructor runs tens of thousands of times per run.
    ///
    /// Output is assetrules.json. It is NOT monuments.json: keeping them separate means a capture
    /// can carry both, and means this never overwrites the file the monument lane reads.
    /// </summary>
    internal static class AssetRuleSweep
    {
        /// Same reach as MonumentDump.RuleDepth, for the same reason — flat data plus one level to
        /// expand a Vector3. Do not raise it.
        private const int RuleDepth = 2;

        /// A run that somehow reaches this many distinct ids is dumping the whole asset library;
        /// stop rather than fill the disk, and say so in the log.
        private const int MaxPrefabs = 20000;

        private const int FlushEvery = 256;

        private static readonly object Gate = new object();
        private static readonly List<object> Prefabs = new List<object>();
        private static readonly HashSet<uint> Seen = new HashSet<uint>();
        private static readonly Dictionary<string, object> Folders = new Dictionary<string, object>(StringComparer.Ordinal);

        private static bool _enabled;
        private static bool _capped;
        private static MethodInfo _findAll;
        /// null means "every prefab"; otherwise the asset path must contain one of these.
        private static string[] _scope;
        private static int _written = -1;
        private static int _sinceFlush;

        internal static void Patch(Harmony harmony)
        {
            var spec = (Environment.GetEnvironmentVariable("MAPX_ASSET_RULES") ?? string.Empty).Trim();
            if (spec.Length == 0 || spec == "0") return;
            _scope = spec == "*" ? null : Terms(spec);

            _findAll = AccessTools.Method(typeof(PrefabAttribute.Library), "FindAll", new[] { typeof(uint) });
            if (_findAll == null) { Trace.Warn("asset rules: PrefabAttribute.Library.FindAll<T>(uint) not found"); return; }

            var constructor = AccessTools.Constructor(typeof(Prefab), new[]
            {
                typeof(string), typeof(GameObject), typeof(GameManager), typeof(PrefabAttribute.Library),
            });
            if (constructor == null) { Trace.Warn("asset rules: Prefab..ctor(string, GameObject, GameManager, Library) not found"); return; }
            harmony.Patch(constructor, postfix: new HarmonyMethod(Self(nameof(PrefabPostfix))));

            var names = AccessTools.Method(typeof(Prefab), "FindPrefabNames",
                new[] { typeof(string), typeof(bool), typeof(bool) });
            if (names == null) Trace.Warn("asset rules: Prefab.FindPrefabNames not found — no folder listings");
            else harmony.Patch(names, postfix: new HarmonyMethod(Self(nameof(NamesPostfix))));

            // Its own flush hook, so this file needs no edit to Baseline.cs — two prefixes on
            // WorldSerialization.Save coexist, and Finish() is idempotent either way.
            var save = typeof(WorldSerialization).GetMethod("Save",
                BindingFlags.Instance | BindingFlags.Public, null, new[] { typeof(string) }, null);
            if (save != null) harmony.Patch(save, new HarmonyMethod(Self(nameof(SavePrefix))));

            _enabled = true;
            Trace.Log("asset rules: enabled (" + (_scope == null ? "every prefab" : string.Join(", ", _scope)) + ")");
        }

        private static void PrefabPostfix(Prefab __instance)
        {
            if (!_enabled || __instance == null) return;
            try { Capture(__instance); }
            catch (Exception e) { Trace.Warn("asset rules: " + e.Message); }
        }

        /// <summary>
        /// The expanded, sorted name list a folder resolves to — the array `Prefab.Load` turns into
        /// `Prefab[]` and `GetRandom(ref seed)` then indexes. Keyed by the flags too: the same folder
        /// resolves to a different array with `useProbabilities` off.
        /// </summary>
        private static void NamesPostfix(string strPrefab, bool useProbabilities, bool useWorldConfig, string[] __result)
        {
            if (!_enabled || __result == null) return;
            if (_scope != null && !InScope(strPrefab)) return;

            var key = strPrefab + "|" + (useProbabilities ? 1 : 0) + (useWorldConfig ? 1 : 0);
            lock (Gate)
            {
                if (Folders.ContainsKey(key)) return;
                Folders[key] = new Dictionary<string, object>
                {
                    { "folder", strPrefab },
                    { "useProbabilities", useProbabilities },
                    { "useWorldConfig", useWorldConfig },
                    { "names", new List<string>(__result) },
                };
            }
        }

        private static void SavePrefix() => Finish();

        internal static void Finish()
        {
            if (!_enabled) return;
            lock (Gate)
            {
                if (Prefabs.Count == _written) return;
                Trace.WriteJson("assetrules.json", new Dictionary<string, object>
                {
                    { "scope", _scope == null ? "*" : string.Join(",", _scope) },
                    { "capped", _capped },
                    // A capture written before the component walk existed carries no
                    // `dungeonComponents` on any record, which is indistinguishable from a run where
                    // no dungeon folder was loaded — and the first reading of
                    // `rules-1337-4500-assets2` was exactly that ambiguity. A reader that requires
                    // this key fails loudly on an old file instead of concluding "no components".
                    { "dungeonWalk", true },
                    { "folders", new List<object>(Folders.Values) },
                    { "prefabs", Prefabs },
                });
                Trace.Log("asset rules: wrote " + Prefabs.Count + " prefabs, " + Folders.Count + " folder listings");
                _written = Prefabs.Count;
            }
        }

        private static void Capture(Prefab prefab)
        {
            if (_scope != null && !InScope(prefab.Name)) return;

            lock (Gate)
            {
                if (!Seen.Add(prefab.ID)) return;
                if (Prefabs.Count >= MaxPrefabs)
                {
                    if (!_capped) Trace.Warn("asset rules: capped at " + MaxPrefabs + " prefabs — narrow MAPX_ASSET_RULES");
                    _capped = true;
                    return;
                }
            }

            var go = prefab.Object;
            var transform = go != null ? go.transform : null;
            var record = new Dictionary<string, object>
            {
                { "id", prefab.ID },
                { "name", prefab.Name },
                { "folder", prefab.Folder },
                // Same two inputs MonumentDump dumps rather than a derived key: PriorityCompare
                // falls back to PrefabPriority.Default where the score falls back to Low, so a
                // missing Parameters and Priority == Lowest are not the same thing.
                { "priority", prefab.Parameters != null ? (int)prefab.Parameters.Priority + 1 : (int)PrefabPriority.Low },
                { "hasParameters", prefab.Parameters != null },
                { "priorityRaw", prefab.Parameters != null ? (int)prefab.Parameters.Priority : (int)PrefabPriority.Default },
                // PrefabParameters.Count is what FindPrefabNames expands an entry by.
                { "parameterCount", prefab.Parameters != null ? prefab.Parameters.Count : 1f },
                // SpawnObject seeds its scale from localScale and its rotation from localRotation.
                { "localPosition", V(transform != null ? transform.localPosition : Vector3.zero) },
                { "localRotation", Q(transform != null ? transform.localRotation : Quaternion.identity) },
                { "localScale", V(transform != null ? transform.localScale : Vector3.one) },
            };

            var volumeChecks = 0;
            foreach (var pair in new (string, Type)[]
            {
                ("terrainFilters", typeof(TerrainFilter)),
                ("terrainAnchors", typeof(TerrainAnchor)),
                ("terrainChecks", typeof(TerrainCheck)),
                ("terrainModifiers", typeof(TerrainModifier)),
                ("terrainPlacements", typeof(TerrainPlacement)),
                ("waterChecks", typeof(WaterCheck)),
                ("decorComponents", typeof(DecorComponent)),
                ("environmentVolumeChecks", typeof(EnvironmentVolumeCheck)),
                // Read by PathList.SpawnObjectsNeighborAligned via ApplySequenceReplacement, which
                // can swap the prefab a draw selected for a different one. Absent from
                // MonumentDump because no monument placer aligns to neighbours.
                ("pathSequences", typeof(PathSequence)),
            })
            {
                var attributes = Attributes(prefab, pair.Item2);
                if (pair.Item2 == typeof(EnvironmentVolumeCheck)) volumeChecks = attributes.Count;
                record[pair.Item1] = attributes;
            }

            // Only when something reads them. The volumes are a GetComponentsInChildren walk over
            // every prefab in the run, and a prefab with no EnvironmentVolumeCheck never consults
            // its own volumes during placement.
            record["environmentVolumes"] = volumeChecks > 0 ? Volumes(go) : new List<object>();

            // The build-288 placement gate on all five decor/cliff placers. Not in the loop above:
            // FieldWalker's depth cap truncates the Vector3 elements of Ring, and Ring is the whole
            // of the geometry. See PrefabRules.TerrainFootprintOf for what the two halves answer.
            record["terrainFootprint"] = PrefabRules.TerrainFootprintOf(prefab);

            // The dungeon stages are the one case PrefabAttribute cannot answer: DungeonGridCell,
            // DungeonGridLink, DungeonBaseLink and DungeonBaseTransition are MonoBehaviours on the
            // prefab, not attributes in the library, so FindAll<T> never sees them and every rule
            // array above comes back correct and useless. Not gated on the nine dungeon folders:
            // the entrances (harbors, underwater labs) are monuments carrying grid/base links and
            // the TerrainPathConnects GenerateDungeonBase starts from.
            record["dungeonComponents"] = DungeonComponents(go);

            lock (Gate)
            {
                Prefabs.Add(record);
                if (++_sinceFlush < FlushEvery) return;
                _sinceFlush = 0;
            }
            // Outside the lock only in the sense that Finish takes it again; a run killed before
            // WorldSerialization.Save still leaves everything up to the last 256 ids on disk.
            Finish();
        }

        /// Everything the two dungeon stages read off a cell prefab. Flat by design: the port needs
        /// the socket transforms and the volume boxes, not the hierarchy they live in.
        private static Dictionary<string, object> DungeonComponents(GameObject go)
        {
            var out_ = new Dictionary<string, object>();
            if (go == null) return out_;

            var cells = new List<object>();
            foreach (DungeonGridCell cell in go.GetComponentsInChildren(typeof(DungeonGridCell), true))
            {
                var avoid = new List<object>();
                if (cell.AvoidNeighbours != null)
                    foreach (var reference in cell.AvoidNeighbours)
                        if (reference != null) avoid.Add(reference.resourceID);
                cells.Add(new Dictionary<string, object>
                {
                    { "north", cell.North.ToString() }, { "south", cell.South.ToString() },
                    { "west", cell.West.ToString() }, { "east", cell.East.ToString() },
                    { "northVariant", cell.NorthVariant.ToString() },
                    { "southVariant", cell.SouthVariant.ToString() },
                    { "westVariant", cell.WestVariant.ToString() },
                    { "eastVariant", cell.EastVariant.ToString() },
                    { "avoidNeighbours", avoid },
                    { "replaceable", cell.Replaceable },
                });
            }
            out_["gridCells"] = cells;

            var gridLinks = new List<object>();
            foreach (DungeonGridLink link in go.GetComponentsInChildren(typeof(DungeonGridLink), true))
            {
                gridLinks.Add(new Dictionary<string, object>
                {
                    { "upType", link.UpType.ToString() }, { "downType", link.DownType.ToString() },
                    { "priority", link.Priority }, { "rotation", link.Rotation },
                    { "upSocket", Socket(link.UpSocket) }, { "downSocket", Socket(link.DownSocket) },
                });
            }
            out_["gridLinks"] = gridLinks;

            var baseLinks = new List<object>();
            foreach (DungeonBaseLink link in go.GetComponentsInChildren(typeof(DungeonBaseLink), true))
            {
                var sockets = new List<object>();
                foreach (DungeonBaseSocket socket in
                         link.GetComponentsInChildren(typeof(DungeonBaseSocket), true))
                {
                    var record = Socket(socket.transform);
                    record["type"] = socket.Type.ToString();
                    record["male"] = socket.Male;
                    record["female"] = socket.Female;
                    sockets.Add(record);
                }
                var volumes = new List<object>();
                foreach (DungeonVolume volume in
                         link.GetComponentsInChildren(typeof(DungeonVolume), true))
                {
                    // GetBounds composes bounds.center/size with the volume transform's LOCAL
                    // position and rotation, so all four are needed and the world triple is not.
                    var record = Socket(volume.transform);
                    record["center"] = V(volume.bounds.center);
                    record["size"] = V(volume.bounds.size);
                    volumes.Add(record);
                }
                baseLinks.Add(new Dictionary<string, object>
                {
                    { "type", link.Type.ToString() }, { "cost", link.Cost },
                    { "maxFloor", link.MaxFloor }, { "maxCountLocal", link.MaxCountLocal },
                    { "maxCountGlobal", link.MaxCountGlobal },
                    { "maxCountIdentifier", link.MaxCountIdentifier },
                    { "sockets", sockets }, { "volumes", volumes },
                });
            }
            out_["baseLinks"] = baseLinks;

            var transitions = new List<object>();
            foreach (DungeonBaseTransition transition in
                     go.GetComponentsInChildren(typeof(DungeonBaseTransition), true))
            {
                transitions.Add(new Dictionary<string, object>
                {
                    { "type", transition.Type.ToString() },
                    { "neighbour1", transition.Neighbour1.ToString() },
                    { "neighbour2", transition.Neighbour2.ToString() },
                });
            }
            out_["baseTransitions"] = transitions;

            var connects = new List<object>();
            foreach (TerrainPathConnect connect in go.GetComponentsInChildren(typeof(TerrainPathConnect), true))
            {
                connects.Add(new Dictionary<string, object>
                {
                    { "name", connect.name }, { "type", connect.Type.ToString() },
                });
            }
            out_["pathConnects"] = connects;
            return out_;
        }

        /// A socket is only ever read as `position + rotation * socket.localPosition`, so the local
        /// pair is the whole of it. `name` is for reading the dump, not for the port.
        private static Dictionary<string, object> Socket(Transform transform)
        {
            if (transform == null) return new Dictionary<string, object> { { "missing", true } };
            return new Dictionary<string, object>
            {
                { "name", transform.name },
                { "localPosition", V(transform.localPosition) },
                { "localRotation", Q(transform.localRotation) },
                { "localScale", V(transform.localScale) },
            };
        }

        private static List<object> Volumes(GameObject go)
        {
            var volumes = new List<object>();
            if (go == null) return volumes;
            foreach (EnvironmentVolume volume in go.GetComponentsInChildren(typeof(EnvironmentVolume), true))
            {
                volumes.Add(new Dictionary<string, object>
                {
                    { "type", volume.Type.ToString() },
                    { "center", V(volume.Center) },
                    { "size", V(volume.Size) },
                    { "position", V(volume.transform.position) },
                    { "rotation", Q(volume.transform.rotation) },
                    { "lossyScale", V(volume.transform.lossyScale) },
                    { "activeInHierarchy", volume.gameObject.activeInHierarchy },
                });
            }
            return volumes;
        }

        /// <summary>
        /// The prefab attribute library's own records, walked by the same FieldWalker MonumentDump
        /// uses — with `prefabAttribute` dropped.
        ///
        /// That one field is the whole reason monuments.json is a gigabyte: it is the back-reference
        /// to the Library, and at RuleDepth 2 it expands to a dictionary of every prefab id in the
        /// game, once per attribute. harbor_1 alone carries 135 filters and 21 modifiers, each with
        /// its own copy. Nothing in the port reads it.
        /// </summary>
        private static List<object> Attributes(Prefab prefab, Type type)
        {
            var result = new List<object>();
            if (prefab?.Attribute == null) return result;

            var found = _findAll.MakeGenericMethod(type).Invoke(prefab.Attribute, new object[] { prefab.ID });
            foreach (var attribute in (Array)found)
            {
                var entry = FieldWalker.Deep(attribute, RuleDepth);
                entry.Remove("prefabAttribute");
                // The other back-reference, and the same argument: GameManager expands to the
                // whole preprocessed prefab list once per attribute. Dropping both took a 4500
                // sweep from 86 MB to a few.
                entry.Remove("gameManager");
                entry["$type"] = attribute.GetType().Name;
                result.Add(entry);
            }
            return result;
        }

        private static bool InScope(string name)
        {
            if (string.IsNullOrEmpty(name)) return false;
            foreach (var term in _scope)
                if (name.IndexOf(term, StringComparison.OrdinalIgnoreCase) >= 0) return true;
            return false;
        }

        private static string[] Terms(string spec)
        {
            var terms = new List<string>();
            foreach (var part in spec.Split(','))
                if (part.Trim().Length > 0) terms.Add(part.Trim());
            return terms.ToArray();
        }

        private static MethodInfo Self(string name) =>
            AccessTools.Method(typeof(AssetRuleSweep), name);

        /// Decimal plus raw IEEE-754 `bits`; worldgen's dungeon reader reads only the bits — see
        /// PlacementMatrixDump for why a decimal round trip is not trusted to the ulp.
        private static Dictionary<string, object> V(Vector3 v) => new Dictionary<string, object>
        {
            { "x", v.x }, { "y", v.y }, { "z", v.z },
            { "bits", new List<uint> { Raw(v.x), Raw(v.y), Raw(v.z) } },
        };

        private static Dictionary<string, object> Q(Quaternion q) => new Dictionary<string, object>
        {
            { "x", q.x }, { "y", q.y }, { "z", q.z }, { "w", q.w },
            { "bits", new List<uint> { Raw(q.x), Raw(q.y), Raw(q.z), Raw(q.w) } },
        };

        private static uint Raw(float value) => BitConverter.ToUInt32(BitConverter.GetBytes(value), 0);
    }
}
