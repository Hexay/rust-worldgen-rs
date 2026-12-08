using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The two dungeon stages' inputs and outputs.
    ///
    /// Neither <c>GenerateDungeonBase</c> nor <c>GenerateDungeonGrid</c> writes a map directly. What
    /// they write is a list of spawned prefabs, and the only map delta is whatever those prefabs'
    /// TerrainModifiers leave behind when <c>World.AddPrefab</c> applies them — 321 topology cells
    /// at size 1000 for the base stage. A snapshot pair therefore scores almost nothing — which is
    /// what these dumps exist to fix. Both stages are now ported and scored against them, and both
    /// read EXACT on all four layers at size 1000 — <c>GenerateDungeonBase</c> only once
    /// <see cref="NegativeZeroConverter"/> let a capture record the sign of a zero.
    ///
    /// Two files, because they have different lifetimes:
    ///
    /// - <b>dungeonrules.json</b> is asset state — the socket, volume and cost data on every prefab
    ///   in the four (base) and five (grid) autospawn folders. It does not vary with seed or size,
    ///   so one capture answers for every trace and <c>placer::rules::sibling_dump</c> finds it.
    /// - <b>dungeon.json</b> is run state — the entrances as they stood when the stage ran, and
    ///   <c>segmentsTotal</c> as it stood when the stage finished. Per seed and size.
    ///
    /// The segment list is the real oracle and is strictly richer than <c>prefabs.json</c>: the
    /// world dump keeps only segments with a non-null prefab (so the entrance start segment, which
    /// seeds every socket match, is invisible) and keeps none of <c>score</c>, <c>cost</c> or
    /// <c>floor</c>, which are what a blame table needs.
    ///
    /// <c>Prefab.Load&lt;T&gt;</c> is resolved and invoked by reflection, never patched: Mono shares
    /// one native body across reference-type instantiations, so a patch on the generic method fires
    /// for every T with an array of the wrong element type. See docs/spec/NATIVE-READING.md — that mistake
    /// killed GenerateDungeonGrid once already. Calling through reflection instantiates normally.
    ///
    /// MAPX_DUNGEON_DUMP=1 enables it.
    /// </summary>
    internal static partial class DungeonDump
    {
        private static readonly List<object> _rules = new List<object>();
        private static readonly HashSet<string> _seenRules = new HashSet<string>(StringComparer.Ordinal);
        private static readonly List<object> _runs = new List<object>();
        private static bool _enabled;
        private static MethodInfo _loadDefinition;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_DUNGEON_DUMP");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;

            // Prefab.Load has eight overloads and AccessTools matches on name first, which throws
            // AmbiguousMatchException on the generic ones — resolved by signature by hand.
            foreach (var candidate in typeof(Prefab).GetMethods(BindingFlags.Public | BindingFlags.Static))
            {
                if (candidate.Name != "Load" || !candidate.IsGenericMethodDefinition) continue;
                var parameters = candidate.GetParameters();
                if (parameters.Length != 5 || parameters[0].ParameterType != typeof(string)) continue;
                _loadDefinition = candidate;
                break;
            }
            if (_loadDefinition == null)
            {
                Trace.Warn("dungeon dump: Prefab.Load<T>(string, ...) not found");
                return;
            }

            PrefabRules.Init();

            var patched = 0;
            patched += TryPatch(harmony, typeof(GenerateDungeonBase), nameof(BasePrefix), nameof(BasePostfix));
            patched += TryPatch(harmony, typeof(GenerateDungeonGrid), nameof(GridPrefix), nameof(GridPostfix));
            if (patched == 0) return;

            _enabled = true;
            Trace.Log("dungeon dump: enabled (" + patched + " stages)");
        }

        private static int TryPatch(Harmony harmony, Type type, string prefix, string postfix)
        {
            var process = AccessTools.Method(type, "Process", new[] { typeof(uint) });
            if (process == null) { Trace.Warn("dungeon dump: " + type.Name + ".Process(uint) not found"); return 0; }
            try
            {
                harmony.Patch(process,
                    new HarmonyMethod(AccessTools.Method(typeof(DungeonDump), prefix)),
                    postfix == null ? null : new HarmonyMethod(AccessTools.Method(typeof(DungeonDump), postfix)));
                return 1;
            }
            catch (Exception ex) { Trace.Warn("dungeon dump: cannot patch " + type.Name + " — " + ex.Message); return 0; }
        }

        // ---------------------------------------------------------------- GenerateDungeonBase

        private static void BasePrefix(object __instance)
        {
            if (!_enabled) return;
            try
            {
                LoadFolder<DungeonBaseLink>(__instance, "EntranceFolder");
                LoadFolder<DungeonBaseLink>(__instance, "LinkFolder");
                LoadFolder<DungeonBaseLink>(__instance, "EndFolder");
                LoadFolder<DungeonBaseTransition>(__instance, "TransitionFolder");
                Flush();
            }
            catch (Exception e) { Trace.Warn("dungeon dump: base prefix — " + e.Message); }
        }

        /// <summary>
        /// The entrances and the finished segment list, read after Process returns.
        ///
        /// Entrances are read here rather than in the prefix on purpose: DungeonBaseInfo.Awake
        /// registers into TerrainMeta.Path.DungeonBaseEntrances and nothing in this stage adds to
        /// the list, so the two moments hold the same entrances — but only the postfix can pair
        /// them with the segments they produced.
        /// </summary>
        private static void BasePostfix(object __instance)
        {
            if (!_enabled) return;
            try
            {
                _runs.Add(new Dictionary<string, object>
                {
                    { "class", "GenerateDungeonBase" },
                    { "connectionType", Field(__instance, "ConnectionType")?.ToString() },
                    { "entranceFolder", Field(__instance, "EntranceFolder") },
                    { "linkFolder", Field(__instance, "LinkFolder") },
                    { "endFolder", Field(__instance, "EndFolder") },
                    { "transitionFolder", Field(__instance, "TransitionFolder") },
                    { "entrances", BaseEntrances() },
                    { "segments", Segments(Field(__instance, "segmentsTotal") as IEnumerable) },
                });
                Flush();
            }
            catch (Exception e) { Trace.Warn("dungeon dump: base postfix — " + e.Message); }
        }

        /// <summary>
        /// TerrainMeta.Path.DungeonBaseEntrances. The list is internal to Assembly-CSharp, so it is
        /// reached the way Snapshots.WriteLandmarks reaches Monuments.
        ///
        /// GenerateDungeonBase reads three things off each entrance and nothing else: the transform
        /// (which becomes the start segment's pose), the TerrainPathConnect children — only their
        /// <c>Type</c>, since the loop uses them purely as a counter and a filter — and
        /// <c>GetComponentInChildren&lt;DungeonBaseLink&gt;()</c>, whose sockets every first
        /// placement attaches to.
        /// </summary>
        private static List<object> BaseEntrances()
        {
            var result = new List<object>();
            var path = TerrainMeta.Path;
            if (path == null) return result;

            var list = typeof(TerrainPath)
                .GetField("DungeonBaseEntrances", BindingFlags.Instance | BindingFlags.NonPublic)
                ?.GetValue(path) as IEnumerable;
            if (list == null)
            {
                Trace.Warn("dungeon dump: TerrainPath.DungeonBaseEntrances not found");
                return result;
            }

            foreach (DungeonBaseInfo entrance in list)
            {
                if (entrance == null) continue;
                var connects = new List<object>();
                foreach (TerrainPathConnect connect in entrance.GetComponentsInChildren(typeof(TerrainPathConnect), true))
                    connects.Add(new Dictionary<string, object>
                    {
                        { "type", connect.Type.ToString() },
                        { "position", PrefabRules.V(connect.transform.position) },
                    });

                result.Add(new Dictionary<string, object>
                {
                    { "name", entrance.name },
                    { "position", PrefabRules.V(entrance.transform.position) },
                    { "rotation", PrefabRules.Q(entrance.transform.rotation) },
                    { "scale", PrefabRules.V(entrance.transform.lossyScale) },
                    { "pathConnects", connects },
                    // GetComponentInChildren, not ...InChildren(true): the stage skips inactive.
                    { "link", LinkOf(entrance.GetComponentInChildren<DungeonBaseLink>()) },
                });
            }
            return result;
        }

        /// <summary>
        /// GenerateDungeonBase.segmentsTotal, in order, walked by field name — DungeonSegment is a
        /// private nested class, so there is no type to reference.
        ///
        /// <c>linkId</c> is the DungeonBaseLink component's instance id, and it is the field that
        /// makes the dump usable: CountLocal/CountGlobal compare links by *reference*, and two
        /// segments placed from the same prefab share one component, so a port keyed on prefab id
        /// alone cannot reproduce those counts.
        /// </summary>
        private static List<object> Segments(IEnumerable segments)
        {
            var result = new List<object>();
            if (segments == null) { Trace.Warn("dungeon dump: segmentsTotal not found"); return result; }

            foreach (var segment in segments)
            {
                if (segment == null) continue;
                var prefab = Field(segment, "prefab") as Prefab;
                var link = Field(segment, "link") as DungeonBaseLink;
                result.Add(new Dictionary<string, object>
                {
                    { "position", PrefabRules.V((Vector3)Field(segment, "position")) },
                    { "rotation", PrefabRules.Q((Quaternion)Field(segment, "rotation")) },
                    { "prefabId", prefab != null ? (object)prefab.ID : null },
                    { "prefabName", prefab != null ? prefab.Name : null },
                    { "linkId", link != null ? (object)link.GetInstanceID() : null },
                    { "score", Field(segment, "score") },
                    { "cost", Field(segment, "cost") },
                    { "floor", Field(segment, "floor") },
                });
            }
            return result;
        }

        // ---------------------------------------------------------------- GenerateDungeonGrid

        /// <summary>
        /// The grid stage's five folders. Captured for completeness only — GenerateDungeonGrid's
        /// placement gate is <c>Prefab.CheckEnvironmentVolumes</c>, which bottoms out in
        /// <c>EnvironmentManager.Check</c> → <c>Physics.OverlapBoxNonAlloc</c> against the live
        /// scene, so no file makes that stage reproducible offline. The base stage's gate is
        /// <c>CheckEnvironmentVolumesOutsideTerrain</c>, which reads only the prefab's own volumes
        /// and the height map, and *is* reproducible.
        /// </summary>
        private static void GridPrefix(object __instance)
        {
            if (!_enabled) return;
            try
            {
                LoadFolder<DungeonGridCell>(__instance, "TunnelFolder");
                LoadFolder<DungeonGridCell>(__instance, "StationFolder");
                LoadFolder<DungeonGridCell>(__instance, "UpwardsFolder");
                LoadFolder<DungeonGridCell>(__instance, "TransitionFolder");
                LoadFolder<DungeonGridLink>(__instance, "LinkFolder");
                _gridBlockers = GridBlockers();
                Flush();
            }
            catch (Exception e) { Trace.Warn("dungeon dump: grid prefix — " + e.Message); }
        }

        /// <summary>
        /// The grid entrances as they stood when the stage ran — the four pieces of asset state
        /// phase 2 (entrances → stations) reads and no other artefact carries.
        ///
        /// `landmarks.json` records a grid entrance as name/position/rotation/scale/cellSize and
        /// `monuments.json`'s dungeonEntrance as five scalars; neither carries the entrance's
        /// DungeonVolume (the `bounds.Intersects2D` reject) or its DungeonGridLink sockets (which
        /// seed every link chain). The TerrainPathConnect world positions are dumped rather than
        /// composed from monuments.json's `$rootPosition` against landmarks.json: that composition
        /// is exactly the 1-ulp parent-chain risk that PORT-STATUS §D.1 records as the cause of
        /// both 4500 layout failures.
        /// </summary>
        private static void GridPostfix(object __instance)
        {
            if (!_enabled) return;
            try
            {
                _runs.Add(new Dictionary<string, object>
                {
                    { "class", "GenerateDungeonGrid" },
                    { "tunnelFolder", Field(__instance, "TunnelFolder") },
                    { "stationFolder", Field(__instance, "StationFolder") },
                    { "upwardsFolder", Field(__instance, "UpwardsFolder") },
                    { "transitionFolder", Field(__instance, "TransitionFolder") },
                    { "linkFolder", Field(__instance, "LinkFolder") },
                    { "entrances", GridEntrances() },
                    { "blockers", _gridBlockers },
                });
                Flush();
            }
            catch (Exception e) { Trace.Warn("dungeon dump: grid postfix — " + e.Message); }
        }

        /// <summary>TerrainMeta.Path.DungeonGridEntrances, reached the way Snapshots does.</summary>
        private static List<object> GridEntrances()
        {
            var result = new List<object>();
            var path = TerrainMeta.Path;
            if (path == null) { Trace.Warn("dungeon dump: TerrainMeta.Path is null at the grid postfix"); return result; }

            var list = typeof(TerrainPath)
                .GetField("DungeonGridEntrances", BindingFlags.Instance | BindingFlags.NonPublic)
                ?.GetValue(path) as IEnumerable;
            if (list == null)
            {
                Trace.Warn("dungeon dump: TerrainPath.DungeonGridEntrances not found");
                return result;
            }

            foreach (DungeonGridInfo entrance in list)
            {
                if (entrance == null) continue;

                var connects = new List<object>();
                var tunnels = new List<object>();
                foreach (TerrainPathConnect connect in entrance.GetComponentsInChildren(typeof(TerrainPathConnect), true))
                {
                    var type = connect.Type.ToString();
                    connects.Add(new Dictionary<string, object>
                    {
                        { "type", type },
                        { "position", PrefabRules.V(connect.transform.position) },
                    });
                    // Compared by name rather than against the enum: the probe must keep building
                    // against a build that renames a member it does not otherwise use.
                    if (type == "Tunnel") tunnels.Add(PrefabRules.V(connect.transform.position));
                }

                result.Add(new Dictionary<string, object>
                {
                    { "name", entrance.name },
                    { "position", PrefabRules.V(entrance.transform.position) },
                    { "rotation", PrefabRules.Q(entrance.transform.rotation) },
                    { "lossyScale", PrefabRules.V(entrance.transform.lossyScale) },
                    { "cellSize", entrance.CellSize },
                    { "pathConnects", connects },
                    { "tunnelConnects", tunnels },
                    { "dungeonVolume", VolumeOf(entrance.GetComponentInChildren<DungeonVolume>()) },
                    { "gridLink", GridLinkOf(entrance.GetComponentInChildren<DungeonGridLink>()) },
                });
            }

            if (result.Count == 0)
                Trace.Warn("dungeon dump: DungeonGridEntrances walked to ZERO entrances — phase 2 of "
                    + "GenerateDungeonGrid has no input and this dump cannot drive it");
            else
                Trace.Log("dungeon dump: " + result.Count + " grid entrance(s), "
                    + CountNonNull(result, "dungeonVolume") + " with a DungeonVolume, "
                    + CountNonNull(result, "gridLink") + " with a DungeonGridLink");

            return result;
        }

        private static int CountNonNull(List<object> records, string key)
        {
            var count = 0;
            foreach (Dictionary<string, object> record in records)
                if (record.TryGetValue(key, out var value) && value != null) count++;
            return count;
        }

        // ---------------------------------------------------------------- shared

        /// <summary>
        /// Loads one of the stage's folders with the stage's own arguments and records every prefab.
        /// Prefab.Load caches and draws no randomness — Shuffle does, and it runs on the returned
        /// array — so calling it here perturbs neither the seed stream nor the stage's own load.
        ///
        /// useWorldConfig is <c>false</c>, matching both stages; passing true would silently drop
        /// prefabs on a run whose world config disables them.
        /// </summary>
        private static void LoadFolder<T>(object stage, string field) where T : Component
        {
            var folder = Field(stage, field) as string;
            if (string.IsNullOrEmpty(folder)) return;
            var path = "assets/bundled/prefabs/autospawn/" + folder.Trim();

            try
            {
                var loaded = _loadDefinition.MakeGenericMethod(typeof(T))
                    .Invoke(null, new object[] { path, null, null, true, false }) as Array;
                if (loaded == null) return;

                var multiplicity = new Dictionary<uint, int>();
                foreach (var item in loaded)
                {
                    var id = (item as Prefab)?.ID ?? 0u;
                    multiplicity[id] = multiplicity.TryGetValue(id, out var seen) ? seen + 1 : 1;
                }
                var index = 0;
                foreach (var item in loaded)
                {
                    var prefab = item as Prefab;
                    if (prefab == null) continue;
                    Capture(path + "/", prefab, ComponentOf(item), multiplicity[prefab.ID], index++);
                }
            }
            catch (Exception e) { Trace.Warn("dungeon dump: " + path + " — " + e.Message); }
        }

        /// <summary>
        /// <c>Prefab&lt;T&gt;.Component</c>, read by reflection so one call site serves every T.
        ///
        /// It is a public <b>field</b> — <c>public T Component;</c> — not a property. Reading it as
        /// a property returns null silently for every prefab, and nothing downstream treats that as
        /// an error: each record simply carries link, transition, gridCell and gridLink all null.
        /// That shipped a capture with 145 null links, 145 null transitions and zero sockets, which
        /// is what <see cref="Verify"/> now refuses to write.
        /// </summary>
        private static Component ComponentOf(object prefab) =>
            prefab?.GetType().GetField("Component", BindingFlags.Instance | BindingFlags.Public)
                ?.GetValue(prefab) as Component;

        /// <summary>
        /// One prefab record. Keyed by folder+id rather than id alone: the same asset can appear in
        /// two folders and the two stages read different components off it.
        /// </summary>
        private static void Capture(string loadedFrom, Prefab prefab, Component component, int count, int index)
        {
            try
            {
                if (!_seenRules.Add(loadedFrom + "|" + prefab.ID)) return;

                var record = PrefabRules.Identity(prefab, loadedFrom, count);
                // Load order inside the folder. Shuffle is a sequence of index swaps on the array as
                // Load returned it, so the port has to rebuild that array in this order.
                record["loadIndex"] = index;
                record["componentId"] = component != null ? (object)component.GetInstanceID() : null;
                record["componentType"] = component != null ? component.GetType().Name : null;

                record["link"] = LinkOf(component as DungeonBaseLink);
                record["transition"] = TransitionOf(component as DungeonBaseTransition);
                record["gridCell"] = GridCellOf(component as DungeonGridCell);
                record["gridLink"] = GridLinkOf(component as DungeonGridLink);

                // Reached through the hierarchy, not through Prefab<T>.Component. GridLinkOf above
                // only fires when the loaded component IS a DungeonGridLink, so it is non-null on
                // the 22 tunnel-link records and null on all 85 cell records — and the 8
                // tunnel-station prefabs' UpSocket.localPosition, which the station distance metric
                // reads, is in none of them. DungeonVolume is likewise unreachable through
                // PrefabRules.RuleTypes: it is not a PrefabAttribute, and LinkOf's volumes array
                // only runs for a DungeonBaseLink.
                //
                // includeInactive: true, matching LinkOf's socket and volume walks. A loaded prefab
                // root is not guaranteed active, and the no-argument overload silently skips
                // inactive children — which would return null for every record and read exactly
                // like "this prefab has none".
                record["gridVolume"] = VolumeOf(prefab.Object.GetComponentInChildren<DungeonVolume>(true));
                record["gridLinkChild"] = GridLinkOf(prefab.Object.GetComponentInChildren<DungeonGridLink>(true));

                // World.AddPrefab applies these inline, and they are the whole reason the stage
                // leaves a topology delta a snapshot diff can score.
                foreach (var pair in PrefabRules.RuleTypes)
                    record[pair.Item1] = PrefabRules.Attributes(prefab, pair.Item2);

                // CheckEnvironmentVolumesOutsideTerrain reads exactly these, plus the height map.
                record["environmentVolumes"] = PrefabRules.EnvironmentVolumes(prefab.Object);

                // The offset GenerateDungeonGrid's rail-replacement filter adds to every candidate
                // position. Written even when there is no component, because absent-and-null and
                // never-captured are different answers: the offset feeds both the `y < 1` gate and
                // the rail distance, so the port refuses on the second rather than assuming zero.
                record["monumentInfo"] = MonumentInfoPosition(prefab.Object);

                _rules.Add(record);
            }
            catch (Exception e) { Trace.Warn("dungeon dump: " + prefab?.Name + " — " + e.Message); }
        }

        /// <summary>
        /// The prefab's MonumentInfo position, or null when it has none.
        ///
        /// No <c>includeInactive</c>, unlike the gridVolume and gridLinkChild walks above, and for
        /// the opposite reason: this mirrors a call the stage itself makes, so a component on an
        /// inactive child the game cannot see must not be visible here either.
        /// </summary>
        private static object MonumentInfoPosition(GameObject go)
        {
            var info = go != null ? go.GetComponentInChildren<MonumentInfo>() : null;
            return info != null ? PrefabRules.V(info.transform.position) : null;
        }

        /// <summary>
        /// A DungeonBaseLink resolved to scalars.
        ///
        /// Sockets and Volumes are the link's internal cached properties; they are rebuilt here with
        /// the same call the property uses — <c>GetComponentsInChildren(includeInactive: true)</c> —
        /// because the probe assembly cannot see an internal member. Same call, same order.
        /// </summary>
        private static Dictionary<string, object> LinkOf(DungeonBaseLink link)
        {
            if (link == null) return null;

            var sockets = new List<object>();
            foreach (DungeonBaseSocket socket in link.GetComponentsInChildren(typeof(DungeonBaseSocket), true))
                sockets.Add(new Dictionary<string, object>
                {
                    { "id", socket.GetInstanceID() },
                    { "type", socket.Type.ToString() },
                    { "male", socket.Male },
                    { "female", socket.Female },
                    // Verbatim, because the stage reads exactly these three off the transform:
                    // localPosition and localRotation compose the attach pose, forward feeds
                    // FromToRotation. A socket parented below the link root has a localPosition that
                    // is *not* link-relative, and the game uses it as though it were — so the
                    // link-relative spellings are dumped beside it rather than instead of it.
                    { "localPosition", PrefabRules.V(socket.transform.localPosition) },
                    { "localRotation", PrefabRules.Q(socket.transform.localRotation) },
                    { "forward", PrefabRules.V(socket.transform.forward) },
                    { "nested", socket.transform.parent != link.transform },
                    { "linkPosition", PrefabRules.V(link.transform.InverseTransformPoint(socket.transform.position)) },
                });

            var volumes = new List<object>();
            foreach (DungeonVolume volume in link.GetComponentsInChildren(typeof(DungeonVolume), true))
                volumes.Add(VolumeOf(volume));

            return new Dictionary<string, object>
            {
                { "id", link.GetInstanceID() },
                { "name", link.gameObject.name },
                { "type", link.Type.ToString() },
                { "cost", link.Cost },
                { "maxFloor", link.MaxFloor },
                { "maxCountLocal", link.MaxCountLocal },
                { "maxCountGlobal", link.MaxCountGlobal },
                { "maxCountIdentifier", link.MaxCountIdentifier },
                { "sockets", sockets },
                { "volumes", volumes },
            };
        }

        /// <summary>DungeonVolume.GetBounds reads these four and nothing else.</summary>
        private static Dictionary<string, object> VolumeOf(DungeonVolume volume) =>
            volume == null ? null : new Dictionary<string, object>
            {
                { "center", PrefabRules.V(volume.bounds.center) },
                { "size", PrefabRules.V(volume.bounds.size) },
                { "localPosition", PrefabRules.V(volume.transform.localPosition) },
                { "localRotation", PrefabRules.Q(volume.transform.localRotation) },
            };

        private static Dictionary<string, object> TransitionOf(DungeonBaseTransition transition) =>
            transition == null ? null : new Dictionary<string, object>
            {
                { "type", transition.Type.ToString() },
                { "neighbour1", transition.Neighbour1.ToString() },
                { "neighbour2", transition.Neighbour2.ToString() },
            };

        private static Dictionary<string, object> GridCellOf(DungeonGridCell cell)
        {
            if (cell == null) return null;
            // ShouldAvoid compares resourceID against the neighbour's prefab id, so the ids are the
            // whole of what a port needs — the GameObjectRefs around them are not followed.
            var avoid = new List<object>();
            foreach (var reference in cell.AvoidNeighbours ?? new GameObjectRef[0])
                if (reference != null) avoid.Add(reference.resourceID);

            return new Dictionary<string, object>
            {
                { "north", cell.North.ToString() },
                { "south", cell.South.ToString() },
                { "east", cell.East.ToString() },
                { "west", cell.West.ToString() },
                { "northVariant", cell.NorthVariant.ToString() },
                { "southVariant", cell.SouthVariant.ToString() },
                { "eastVariant", cell.EastVariant.ToString() },
                { "westVariant", cell.WestVariant.ToString() },
                { "replaceable", cell.Replaceable },
                { "avoidNeighbours", avoid },
            };
        }

        private static Dictionary<string, object> GridLinkOf(DungeonGridLink link) =>
            link == null ? null : new Dictionary<string, object>
            {
                { "upType", link.UpType.ToString() },
                { "downType", link.DownType.ToString() },
                { "priority", link.Priority },
                { "rotation", link.Rotation },
                { "upSocketPosition", link.UpSocket == null ? null : PrefabRules.V(link.UpSocket.localPosition) },
                { "upSocketRotation", link.UpSocket == null ? null : PrefabRules.Q(link.UpSocket.localRotation) },
                { "downSocketPosition", link.DownSocket == null ? null : PrefabRules.V(link.DownSocket.localPosition) },
                { "downSocketRotation", link.DownSocket == null ? null : PrefabRules.Q(link.DownSocket.localRotation) },
            };

        private static object Field(object instance, string name) =>
            instance == null ? null : AccessTools.Field(instance.GetType(), name)?.GetValue(instance);

        /// <summary>
        /// Counts what is actually populated, and says so on every flush.
        ///
        /// The link/socket graph is the whole input to the placement algorithm, and every consumer
        /// of a missing one degrades quietly — a null link is a legal record, an empty socket list
        /// is a legal link. A capture can therefore be complete-looking and worthless, which is
        /// exactly what happened. These counts make that visible in the run log, and the zero cases
        /// shout rather than whisper.
        /// </summary>
        private static void Verify()
        {
            if (_rules.Count == 0) return;

            int components = 0, links = 0, transitions = 0, sockets = 0, volumes = 0;
            int gridCells = 0, gridLinks = 0, gridLinkChildren = 0, gridVolumes = 0;
            foreach (Dictionary<string, object> record in _rules)
            {
                if (record["componentId"] != null) components++;
                if (record["link"] is Dictionary<string, object> link)
                {
                    links++;
                    sockets += (link["sockets"] as List<object>)?.Count ?? 0;
                    volumes += (link["volumes"] as List<object>)?.Count ?? 0;
                }
                if (record["transition"] != null) transitions++;
                if (record["gridCell"] != null) gridCells++;
                if (record["gridLink"] != null) gridLinks++;
                if (record["gridLinkChild"] != null) gridLinkChildren++;
                if (record["gridVolume"] != null) gridVolumes++;
            }

            Trace.Log("dungeon dump: " + _rules.Count + " prefabs, " + components + " with a component, "
                + links + " links (" + sockets + " sockets, " + volumes + " volumes), "
                + transitions + " transitions");

            if (gridCells > 0 || gridLinks > 0)
            {
                Trace.Log("dungeon dump: grid — " + gridCells + " cells, " + gridLinks + " links, "
                    + gridLinkChildren + " gridLinkChild, " + gridVolumes + " gridVolume");

                // The point of the child walk is the tunnel STATIONS, whose DungeonGridLink and
                // DungeonVolume hang below the root rather than being Prefab<T>.Component. If it
                // adds nothing over gridLink the walk found nothing new and phase 2 stays blocked —
                // and a dump with both columns null is structurally complete and worthless.
                if (gridLinkChildren <= gridLinks)
                    Trace.Warn("dungeon dump: gridLinkChild (" + gridLinkChildren + ") adds nothing over "
                        + "gridLink (" + gridLinks + ") — GetComponentInChildren<DungeonGridLink> found "
                        + "no station sockets; GenerateDungeonGrid phase 2 has no distance metric");
                if (gridVolumes == 0)
                    Trace.Warn("dungeon dump: NOT ONE prefab resolved a DungeonVolume — the "
                        + "bounds.Intersects2D reject in GenerateDungeonGrid phase 2 cannot be reproduced");
            }

            // Not a throw: the dump is written either way so the failure is inspectable, and a
            // half-captured folder is still worth more than nothing. But it must never be silent.
            if (components == 0)
                Trace.Warn("dungeon dump: NO prefab resolved a component — Prefab<T>.Component is a "
                    + "FIELD, not a property; this dump cannot drive GenerateDungeonBase");
            else if (sockets == 0)
                Trace.Warn("dungeon dump: components resolved but NO sockets — the placement graph "
                    + "is empty and this dump cannot drive GenerateDungeonBase");
        }

        /// Written after every stage rather than once at the end: the base stage is followed by
        /// minutes of cliff placement, and a run that dies there must not take the dump with it.
        internal static void Flush()
        {
            if (!_enabled) return;
            Verify();
            Trace.WriteJson("dungeonrules.json", _rules);
            Trace.WriteJson("dungeon.json", _runs);
        }
    }
}
