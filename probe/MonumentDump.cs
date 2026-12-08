using System;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Per-prefab placement metadata for PlaceMonuments, dumped in load order.
    ///
    /// The port cannot evaluate a candidate position without the prefab's own rules: its bounds and
    /// priority decide the score, and the TerrainFilter/Anchor/Check, WaterCheck, DecorComponent and
    /// EnvironmentVolumeCheck arrays decide whether the position is legal at all. All of it lives in
    /// the asset bundles, where reconstructing Unity's component graph is a subsystem of its own —
    /// so it is captured here instead, where the runtime has already resolved it.
    ///
    /// Hooks the Process of each monument placer and loads each ResourceFolder itself, rather than
    /// patching Prefab.Load&lt;MonumentInfo&gt;. Patching a generic method is not safe here: Mono
    /// shares one native body across all reference-type instantiations, so a patch on
    /// Load&lt;MonumentInfo&gt; also fires for Load&lt;DungeonGridInfo&gt; and hands it an array of
    /// the wrong element type. That killed GenerateDungeonGrid with ArrayTypeMismatchException and
    /// cost a 4500 capture.
    ///
    /// Some monuments never pass through a ResourceFolder at all — the train tunnel entrances are
    /// GameObjectRefs inside a DungeonGridInfo asset, spawned by GenerateDungeonGrid — so a second
    /// pass sweeps TerrainMeta.Path.Monuments for anything the folder walk did not reach. Only the
    /// entrances a world spawns are swept: a rules capture needs a seed that spawns every one
    /// (on 27148878 only 6000/1337 of the mapcheck worlds spawns both train_tunnel_double_entrance variants).
    ///
    /// MAPX_MONUMENT_DUMP=1 enables it; output is monuments.json.
    /// </summary>
    internal static class MonumentDump
    {
        /// See PrefabRules.RuleDepth for why this is 2 and must stay 2.
        private const int RuleDepth = PrefabRules.RuleDepth;

        private static readonly List<object> _prefabs = new List<object>();
        private static readonly HashSet<uint> _seen = new HashSet<uint>();
        /// Prefab basenames already recorded, so the scene sweep only pays for what the folder walk
        /// missed. A scene monument's GameObject name has no folder and no ".prefab".
        private static readonly HashSet<string> _seenNames = new HashSet<string>(StringComparer.Ordinal);
        private static bool _enabled;
        private static MethodInfo _load;
        private static int _written = -1;
        /// null means "every folder pays for its rules"; otherwise only the listed ones do.
        private static StageScope _rulesScope;
        /// False when MAPX_MONUMENT_RULES=0 suppresses the rule arrays entirely.
        private static bool _rules = true;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_MONUMENT_DUMP");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;

            // Resolved by hand: Prefab.Load has eight overloads and AccessTools matches the name
            // before the signature, which throws AmbiguousMatchException on the generic ones.
            foreach (var candidate in typeof(Prefab).GetMethods(BindingFlags.Public | BindingFlags.Static))
            {
                if (candidate.Name != "Load" || !candidate.IsGenericMethodDefinition) continue;
                var parameters = candidate.GetParameters();
                if (parameters.Length != 5 || parameters[0].ParameterType != typeof(string)) continue;
                _load = candidate.MakeGenericMethod(typeof(MonumentInfo));
                break;
            }
            if (_load == null)
            {
                Trace.Warn("monument dump: Prefab.Load<MonumentInfo>(string, ...) not found");
                return;
            }

            PrefabRules.Init();

            var folders = Environment.GetEnvironmentVariable("MAPX_MONUMENT_FOLDER");
            _rulesScope = string.IsNullOrEmpty(folders) ? null : new StageScope(folders, folders);

            // MAPX_MONUMENT_RULES=0 drops the rule arrays for every folder, keeping the ids, bounds,
            // priorities and pathConnects — which are free. The rules for all 82 prefabs are 1 GB of
            // JSON, and monuments.json is rewritten after each of the twelve monument stages, so a
            // whole-pipeline capture pays that twelve times. -MonumentSurvey captures them once.
            _rules = (Environment.GetEnvironmentVariable("MAPX_MONUMENT_RULES") ?? string.Empty).Trim() != "0";

            // Three unrelated classes with the same ResourceFolder field and no common base above
            // ProceduralComponent. PlaceMonuments alone misses monument/roadside — gas_station_1 and
            // radtown_1 carry the Power connects three of the game's twenty powerline routes start
            // from — and monument/offshore. All three also expose a `Monuments` GameObjectRef[],
            // which is empty in every shipped instance and is therefore not followed.
            var patched = 0;
            foreach (var type in new[]
            {
                typeof(PlaceMonuments), typeof(PlaceMonumentsRoadside), typeof(PlaceMonumentsOffshore),
            })
            {
                var process = AccessTools.Method(type, "Process", new[] { typeof(uint) });
                if (process == null) { Trace.Warn("monument dump: " + type.Name + ".Process(uint) not found"); continue; }
                harmony.Patch(process, new HarmonyMethod(AccessTools.Method(typeof(MonumentDump), nameof(Prefix))));
                patched++;
            }
            if (patched == 0) return;

            _enabled = true;
            Trace.Log("monument dump: enabled (" + patched + " placers)");
        }

        /// Loads the stage's own folders and dumps them. Prefab.Load caches, and it draws no
        /// randomness — Shuffle does, and that runs on the returned array, not inside Load.
        private static void Prefix(object __instance)
        {
            if (!_enabled || __instance == null) return;
            var resourceFolder = AccessTools.Field(__instance.GetType(), "ResourceFolder")?.GetValue(__instance) as string;
            foreach (var folder in (resourceFolder ?? string.Empty).Split(','))
            {
                if (folder.Trim().Length == 0) continue;
                var path = "assets/bundled/prefabs/autospawn/" + folder.Trim() + "/";
                // The rules cost an attribute-library warmup per prefab — ~2s each, so all 82 add
                // minutes to a run that should take six. Only the folder under study pays it; every
                // other prefab still contributes its id, bounds and priority, which are free.
                var rules = _rules && (_rulesScope == null || _rulesScope.Wants(folder.Trim()));
                try
                {
                    var loaded = (Array)_load.Invoke(null, new object[] { path, null, null, true, true });
                    // A folder may load the same prefab id several times — unique_environment/jungle
                    // loads ue_jungle_swamp_a three times — and each copy gets its own attempt loop
                    // and its own place in the shuffled array. Deduping by id below would erase that,
                    // leaving the element count solvable only by brute-forcing the RNG stream.
                    var multiplicity = new Dictionary<uint, int>();
                    foreach (var item in loaded)
                    {
                        var id = (item as Prefab)?.ID ?? 0u;
                        multiplicity[id] = multiplicity.TryGetValue(id, out var seen) ? seen + 1 : 1;
                    }
                    foreach (var item in loaded)
                        Capture(path, item, rules, multiplicity[(item as Prefab)?.ID ?? 0u]);
                }
                catch (Exception e) { Trace.Warn("monument dump: " + path + " — " + e.Message); }
            }
            // Flushed per stage rather than once at the end: generation runs for minutes after the
            // last monument stage, and a run that dies in the cliffs would otherwise take the whole
            // dump with it. Writing it repeatedly is cheap and idempotent.
            Finish();
        }

        internal static void Finish()
        {
            if (!_enabled) return;
            try { SceneMonuments(); }
            catch (Exception e) { Trace.Warn("monument dump: scene sweep — " + e.Message); }
            Trace.WriteJson("monuments.json", _prefabs);
            if (_prefabs.Count != _written) Trace.Log("monument dump: wrote " + _prefabs.Count + " prefabs");
            _written = _prefabs.Count;
        }

        private static void Capture(string folder, object prefabObject, bool rules, int count)
        {
            try { CaptureInner(folder, prefabObject, rules, count); }
            catch (Exception e) { Trace.Warn("monument dump: " + e.Message); }
        }

        private static void CaptureInner(string folder, object prefabObject, bool rules, int count)
        {
            var prefab = prefabObject as Prefab;
            if (prefab == null || !_seen.Add(prefab.ID)) return;
            _seenNames.Add(Stem(prefab.Name));

            var go = prefab.Object;
            var record = PrefabRules.Identity(prefab, folder, count);

            var info = (prefabObject as Prefab<MonumentInfo>)?.Component;
            record["monumentInfo"] = info != null ? FieldWalker.Deep(info, RuleDepth) : null;

            foreach (var pair in PrefabRules.RuleTypes)
                record[pair.Item1] = rules ? PrefabRules.Attributes(prefab, pair.Item2) : null;

            // The one genuine component: PlaceMonuments reads it with GetComponentsInChildren, and
            // TerrainPathConnect is not a PrefabAttribute so FindAll cannot return it.
            record["pathConnects"] = Connects(go);

            record["environmentVolumes"] = PrefabRules.EnvironmentVolumes(go);
            record["waterBody"] = PrefabRules.WaterBodyOf(go);

            // Resolved rather than walked, for the reason on RuleDepth: FieldWalker stubs any
            // UnityEngine.Object to a $ref, and following this one recurses through the live scene.
            // These five scalars are everything the placement loop reads — MinDistance gates the
            // third clause of the reject test, and the rest drive SnapPosition.
            var entrance = info != null ? info.DungeonEntrance : null;
            record["dungeonEntrance"] = entrance == null ? null : new Dictionary<string, object>
            {
                { "cellSize", entrance.CellSize },
                { "minDistance", entrance.MinDistance },
                { "linkHeight", entrance.LinkHeight },
                { "linkRadius", entrance.LinkRadius },
                { "position", V(entrance.transform.position) },
                // The sixth thing it reads, and the one the port currently ASSUMES is zero.
                { "volume", EntranceVolume(entrance) },
                { "volumes", EntranceVolumes(entrance) },
            };

            _prefabs.Add(record);
        }

        /// <summary>
        /// The one DungeonVolume `DungeonGridInfo.IsValidSpawnPosition` actually consults, and the
        /// offset it composes out of it:
        ///
        /// <code>
        /// OBB bounds = GetComponentInChildren&lt;DungeonVolume&gt;().GetBounds(position, Quaternion.identity);
        /// // DungeonVolume.GetBounds:
        /// position += rotation * (transform.localRotation * bounds.center + transform.localPosition);
        /// </code>
        ///
        /// `prefab/dungeon.rs` took Harbors from 12.6% to 100% by assuming that offset is zero, on a 1-of-23
        /// fit: candidate 9934 rejected at dx=0.00, dz=-3.00, which is exactly where the recorded
        /// stream diverges. Good evidence, not a measurement. `$offset` below is the same expression
        /// evaluated in-game at `rotation = identity` — the call IsValidSpawnPosition makes — so a
        /// port compares one Vector3 rather than re-deriving the composition.
        ///
        /// GetComponentInChildren with NO includeInactive argument, deliberately: the default is
        /// false, the game passes nothing, and an inactive volume the game would skip must not
        /// silently become the answer here. `volumes` below lists all of them, active or not, so a
        /// disagreement is visible rather than mysterious.
        /// </summary>
        private static Dictionary<string, object> EntranceVolume(DungeonGridInfo entrance)
        {
            var volume = entrance.GetComponentInChildren<DungeonVolume>();
            if (volume == null) return null;

            var self = volume.transform;
            var offset = self.localRotation * volume.bounds.center + self.localPosition;
            return new Dictionary<string, object>
            {
                { "name", self.name },
                { "center", V(volume.bounds.center) },
                { "size", V(volume.bounds.size) },
                { "localPosition", V(self.localPosition) },
                { "localRotation", Q(self.localRotation) },
                { "localScale", V(self.localScale) },
                { "$offset", V(offset) },
                { "activeInHierarchy", volume.gameObject.activeInHierarchy },
            };
        }

        /// Every DungeonVolume under the entrance including inactive ones, in GetComponentsInChildren
        /// order. Diagnostic: if this has more than one entry, "the first one" is a choice and the
        /// port has to make the same one.
        private static List<object> EntranceVolumes(DungeonGridInfo entrance)
        {
            var volumes = new List<object>();
            foreach (DungeonVolume volume in entrance.GetComponentsInChildren(typeof(DungeonVolume), true))
            {
                var self = volume.transform;
                volumes.Add(new Dictionary<string, object>
                {
                    { "name", self.name },
                    { "center", V(volume.bounds.center) },
                    { "size", V(volume.bounds.size) },
                    { "localPosition", V(self.localPosition) },
                    { "localRotation", Q(self.localRotation) },
                    { "localScale", V(self.localScale) },
                    { "$offset", V(self.localRotation * volume.bounds.center + self.localPosition) },
                    { "activeInHierarchy", volume.gameObject.activeInHierarchy },
                });
            }
            return volumes;
        }

        /// <summary>
        /// Every TerrainPathConnect under <paramref name="go"/>, in GetComponentsInChildren order —
        /// the order GenerateRailLayout and GenerateRoadLayout see them in before their own sort.
        ///
        /// `$localPosition`/`$localRotation` are the component's own transform, relative to whatever
        /// parented it. `$rootPosition`/`$rootRotation`/`$rootForward` are relative to the prefab
        /// root and are what a port wants: a connect nested two levels down has a localPosition that
        /// means nothing without its parent chain, which is not dumped. `$rootForward` is dumped
        /// rather than derived because GenerateRailLayout walks out along `transform.forward * 7.5`.
        /// </summary>
        private static List<object> Connects(GameObject go)
        {
            var connects = new List<object>();
            if (go == null) return connects;

            var root = go.transform;
            foreach (var component in go.GetComponentsInChildren(typeof(TerrainPathConnect), true))
            {
                var entry = FieldWalker.Deep(component, RuleDepth);
                var self = component.transform;
                entry["$localPosition"] = V(self.localPosition);
                entry["$localRotation"] = Q(self.localRotation);
                entry["$rootPosition"] = V(root.InverseTransformPoint(self.position));
                entry["$rootRotation"] = Q(Quaternion.Inverse(root.rotation) * self.rotation);
                entry["$rootForward"] = V(root.InverseTransformDirection(self.forward));
                entry["$nested"] = self.parent != root;
                connects.Add(entry);
            }
            return connects;
        }

        /// <summary>
        /// Monuments that reached TerrainMeta.Path.Monuments without passing through any placer's
        /// ResourceFolder — today that is train_tunnel_double_entrance_b_72m, a GameObjectRef inside
        /// a DungeonGridInfo that GenerateDungeonGrid spawns, whose Rail connects GenerateRailLayout
        /// then reads. Recorded from the placed instance, so the transform here is world-space; the
        /// connects are still root-relative and so still compose with landmarks.json.
        /// </summary>
        private static void SceneMonuments()
        {
            var path = TerrainMeta.Path;
            if (path == null) return;

            var list = typeof(TerrainPath)
                .GetField("Monuments", BindingFlags.Instance | BindingFlags.NonPublic)
                ?.GetValue(path) as List<MonumentInfo>;
            if (list == null) return;

            foreach (var monument in list)
            {
                if (monument == null) continue;
                var name = monument.name;
                if (name == null || !_seenNames.Add(Stem(name))) continue;

                var go = monument.gameObject;
                // Gotcha: connects read back off a placed instance carry the instance rotation's
                // InverseTransform noise (power_sub_small_2: $rootForward z 1.00000024, 3-8 ulps
                // downstream). The spawned asset is already in GameManager's cache, so read it there.
                var asset = GameManager.server != null ? GameManager.server.FindPrefab(name) : null;
                _prefabs.Add(new Dictionary<string, object>
                {
                    { "source", "scene" },
                    { "name", name },
                    { "type", monument.Type.ToString() },
                    { "count", 1 },
                    // World-space: a scene monument has no prefab record to be local to.
                    { "position", V(go.transform.position) },
                    { "rotation", Q(go.transform.rotation) },
                    { "localScale", V(go.transform.localScale) },
                    // The placed instance's fields, which is what PlaceMonumentsRoadside.GetDistanceInfo
                    // reads off Path.Monuments (HasDungeonLink/WantsDungeonLink, set at PreProcess).
                    { "monumentInfo", FieldWalker.Deep(monument, RuleDepth) },
                    { "pathConnects", Connects(asset != null ? asset : go) },
                    { "pathConnectsFrom", asset != null ? "asset" : "instance" },
                });
            }
        }

        private static string Stem(string name) => PrefabRules.Stem(name);

        private static Dictionary<string, object> V(Vector3 v) => PrefabRules.V(v);

        private static Dictionary<string, object> Q(Quaternion q) => PrefabRules.Q(q);
    }
}
