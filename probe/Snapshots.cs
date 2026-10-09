using System;
using System.Collections.Generic;
using System.Reflection;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Per-stage layer snapshots — the ground truth a ported stage is diffed against.
    ///
    /// traces/*/layers/ holds only the FINAL maps, so it cannot validate any stage but the last.
    /// Snapshots are opt-in via the MAPX_SNAPSHOT env var (comma-separated stage class names, or
    /// "*") because a full run at size 4500 would write 90 x 105 MB. A name may be qualified with
    /// an order — "PlaceMonuments@39" — to pick one instance of a class that appears many times.
    /// </summary>
    internal static class Snapshots
    {
        private static HashSet<string> _wanted;
        private static bool _all;
        private static bool _terrainWritten;
        private static bool _full;
        private static bool _dedup;
        /// The last "-out" directory written, which the next "-in" is byte-identical to.
        private static string _lastOut;

        internal static void Init()
        {
            _full = Environment.GetEnvironmentVariable("MAPX_SNAPSHOT_FULL") == "1";
            _dedup = Environment.GetEnvironmentVariable("MAPX_SNAPSHOT_DEDUP") == "1";

            var spec = Environment.GetEnvironmentVariable("MAPX_SNAPSHOT");
            if (string.IsNullOrEmpty(spec)) return;

            if (spec.Trim() == "*") { _all = true; Trace.Log("snapshots: all stages"); return; }

            _wanted = new HashSet<string>(StringComparer.Ordinal);
            foreach (var name in spec.Split(','))
                if (name.Trim().Length > 0) _wanted.Add(name.Trim());

            Trace.Log("snapshots: " + string.Join(",", new List<string>(_wanted).ToArray()));
        }

        internal static bool Enabled => _all || _wanted != null;

        /// <summary>
        /// The stage's input, so a ported stage can be diffed in isolation without every stage
        /// before it also being ported. Written to &lt;order&gt;-&lt;stage&gt;-in/.
        /// </summary>
        internal static void Before(int order, string stage, bool component) => Dump(order, stage, "-in", component);

        internal static void After(int order, string stage, bool component) => Dump(order, stage, "", component);

        private static void Dump(int order, string stage, string suffix, bool component)
        {
            if (!Enabled) return;
            // "*" means every *stage*, not every patched Process. StagePatches also patches the
            // MonumentNode and ProceduralObject tiers with the same prefix, and the unseeded object
            // tier fires 6,080 times at size 4500 (traces/4500-1337/stages.jsonl) — snapshotting
            // those would write ~1.3 TB and never finish. Named requests still reach any tier.
            if (_all && !component) return;
            // "PlaceMonuments@39" picks one instance. Eighteen stages share that class name, and
            // snapshotting them all at size 4500 is 36 x ~105 MB for the sake of one.
            if (!_all && !_wanted.Contains(stage) && !_wanted.Contains(stage + "@" + order)) return;

            var name = order.ToString("D3") + "-" + stage + suffix;
            var dir = "snapshots/" + name + "/";

            // A stage's input is byte-identical to the previous stage's output: only ShouldRun runs
            // between an After and the next Before, and it writes no map. A pointer instead of a
            // copy halves a whole-pipeline capture — 24.9 GB to 12.5 GB at size 4500. Readers
            // resolve it in verify::snapshot_dir.
            //
            // SOUND ONLY FOR MAPX_SNAPSHOT='*'. `_lastOut` is the last WANTED stage, not the last
            // stage, so with a sparse list the pointer silently spans every skipped map-writing
            // stage in between — "067-GenerateRoadRing-in" -> "051-GenerateRailLayout" across
            // sixteen of them. Readers FOLLOW the pointer, they do not verify it, so the stage is
            // scored against terrain from thirty orders earlier and reads as a clean pass or as an
            // unexplainable failure with nothing naming the cause. A targeted capture must leave
            // MAPX_SNAPSHOT_DEDUP unset; scripts/capture/probe-run.ps1's -Snapshot profile does.
            if (_dedup && suffix == "-in" && _lastOut != null)
            {
                Trace.WriteBytes(dir + "same-as.txt", System.Text.Encoding.UTF8.GetBytes(_lastOut));
                return;
            }

            try
            {
                WriteTerrain();
                Write(dir + "height.bin", () => TerrainMeta.HeightMap?.ToByteArray());
                Write(dir + "biome.bin", () => TerrainMeta.BiomeMap?.ToByteArray());
                Write(dir + "topology.bin", () => TerrainMeta.TopologyMap?.ToByteArray());
                Write(dir + "splat.bin", () => TerrainMeta.SplatMap?.ToByteArray());
                // 32 MB each at size 4500 and no ported stage reads either, so they are opt-in:
                // a snapshot pair costs 190 MB with them and 126 MB without.
                if (_full)
                {
                    Write(dir + "water.bin", () => TerrainMeta.WaterMap?.ToByteArray());
                    Write(dir + "alpha.bin", () => TerrainMeta.AlphaMap?.ToByteArray());
                }
                // SpawnFilter.GetFactor returns 0 wherever this is set, so every placement stage
                // after the rail and road stages (24-36) that write it needs it as an input.
                Write(dir + "placement.bin", () => TerrainMeta.PlacementMap?.ToByteArray());
                PathDump.Write(dir);
                WriteLandmarks(dir);
                // Only after a clean write: a partial directory must not become the target the next
                // stage's "-in" points at.
                if (suffix != "-in") _lastOut = name;
            }
            catch (Exception ex)
            {
                Trace.Warn("snapshot " + stage + suffix + " failed — " + ex.Message);
            }
        }

        private static void Write(string path, Func<byte[]> read)
        {
            var bytes = read();
            if (bytes != null) Trace.WriteBytes(path, bytes);
        }

        /// <summary>
        /// TerrainMeta.Path.Monuments and .DungeonGridEntrances, which GetDistanceInfo iterates.
        /// Both accumulate across every earlier monument stage, so they are part of a stage's INPUT
        /// and cannot be derived from the stage itself — hence per snapshot, not once per run.
        ///
        /// obbBounds is dumped verbatim beside the transform: MonumentInfo builds it in Awake with
        /// the three-argument OBB ctor (no scale), and a transform moved after Awake would leave
        /// the two disagreeing — the dumped one is what SqrDistance actually uses.
        /// </summary>
        private static void WriteLandmarks(string dir)
        {
            var path = TerrainMeta.Path;
            if (path == null) return;

            var monuments = new List<object>();
            foreach (var monument in Field<List<MonumentInfo>>(path, "Monuments") ?? new List<MonumentInfo>())
            {
                if (monument == null) continue;

                var record = Placed(monument.name, monument.transform);
                record["type"] = monument.Type.ToString();
                record["tier"] = (int)monument.Tier;
                record["bounds"] = new Dictionary<string, object>
                {
                    { "center", Xyz(monument.Bounds.center) },
                    { "size", Xyz(monument.Bounds.size) },
                };
                if (ObbBounds?.GetValue(monument) is OBB obb)
                {
                    record["obbBounds"] = new Dictionary<string, object>
                    {
                        { "position", Xyz(obb.position) },
                        { "extents", Xyz(obb.extents) },
                        { "rotation", new[] { obb.rotation.x, obb.rotation.y, obb.rotation.z, obb.rotation.w } },
                        // The three axes and reject are what GJK actually reads, and they are
                        // dumped rather than re-derived from rotation because OBB.Transform mutates
                        // rotation and extents while leaving the axes stale — a struct whose axes
                        // disagree with its own quaternion is representable and does occur.
                        { "forward", Xyz(obb.forward) },
                        { "right", Xyz(obb.right) },
                        { "up", Xyz(obb.up) },
                        { "reject", obb.reject },
                    };
                }
                record["pathConnects"] = WorldConnects(monument.gameObject);
                monuments.Add(record);
            }

            var entrances = new List<object>();
            foreach (var entrance in Field<List<DungeonGridInfo>>(path, "DungeonGridEntrances") ?? new List<DungeonGridInfo>())
            {
                if (entrance == null) continue;
                var record = Placed(entrance.name, entrance.transform);
                record["cellSize"] = entrance.CellSize;
                record["pathConnects"] = WorldConnects(entrance.gameObject);
                entrances.Add(record);
            }

            ReportConnects(dir, monuments, entrances);

            Trace.WriteJson(dir + "landmarks.json", new Dictionary<string, object>
            {
                { "monuments", monuments },
                { "dungeonGridEntrances", entrances },
                // CheckEnvironmentVolumes is a PhysX overlap against live scene colliders, which no
                // snapshot can reproduce. This is ~3650 from order 13 on, so a non-zero count does
                // NOT mean the gate bites — see PLACEMENT-SPEC 4e.
                { "environmentVolumesInWorld", EnvironmentVolumeCount() },
            });
        }

        /// <summary>
        /// Every TerrainPathConnect under a PLACED landmark, in GetComponentsInChildren order — the
        /// order GenerateRailLayout and GenerateRoadLayout see them in before their own sort, and the
        /// same order monuments.json records for the prefab, so the two join positionally.
        ///
        /// World position and forward straight off the native Transform, which walks the ancestor
        /// chain in local space (localScale, localRotation, localPosition per level) — a chain no
        /// artefact carries. Composing monuments.json's root-relative triple onto this monument's
        /// transform instead disagrees in the last two to four bits whenever the connector is nested
        /// (`train_tunnel_double_entrance_b_72m` is parented under the network GenerateDungeonGrid
        /// builds), and the required correction is not a function of anything captured: it flips
        /// sign in x between two such entrances whose localPosition is identical and whose rotation
        /// is the only difference. Recording the composed answer is the only close, and it was the
        /// whole of the GenerateRailLayout and "Trail Layout" residual.
        ///
        /// <c>includeInactive: true</c>, matching <see cref="MonumentDump"/>'s <c>Connects</c> — the
        /// set the port's prefab library is keyed on. The no-argument overload skips inactive
        /// children and returns a SHORTER list that reads exactly like "this monument has fewer
        /// connects", silently changing which endpoints the layout stages see.
        ///
        /// **Both lanes wrote this walk independently and they disagreed only on key names.** These
        /// are the ones with a live reader (`stagekit/monument/connects.rs`, behind the PROVEN 4500 road and
        /// rail rows) and the ones every trace on disk already carries, so they win. main's copy also
        /// recorded `rotation`, `lossyScale` and `nested`; those are dropped rather than renamed —
        /// nothing reads them, and a key rename would strand the whole captured corpus.
        /// </summary>
        private static List<object> WorldConnects(GameObject go)
        {
            var connects = new List<object>();
            if (go == null) return connects;

            foreach (TerrainPathConnect connect in go.GetComponentsInChildren(typeof(TerrainPathConnect), true))
            {
                if (connect == null) continue;
                var self = connect.transform;
                connects.Add(new Dictionary<string, object>
                {
                    { "Type", connect.Type.ToString() },
                    { "$worldPosition", Xyz(self.position) },
                    // GenerateRailLayout walks out from the connect along transform.forward in 7.5 m
                    // steps, so the orientation is as load-bearing as the point.
                    { "$worldForward", Xyz(self.forward) },
                });
            }
            return connects;
        }

        /// <summary>
        /// Counts what was actually walked, and says so.
        ///
        /// An empty connect list is a legal record — most monuments have none — so a walk that finds
        /// nothing anywhere is structurally indistinguishable from a correct capture and would ship
        /// a landmarks.json that closes nothing. The zero case shouts; the rest logs only when the
        /// tally changes, because this runs once per snapshot directory and there are 150+ of them.
        /// </summary>
        private static void ReportConnects(string dir, List<object> monuments, List<object> entrances)
        {
            int landmarks = monuments.Count + entrances.Count, with = 0, total = 0;
            foreach (var list in new[] { monuments, entrances })
                foreach (Dictionary<string, object> record in list)
                {
                    var count = (record["pathConnects"] as List<object>)?.Count ?? 0;
                    if (count > 0) with++;
                    total += count;
                }

            if (landmarks > 0 && total == 0)
            {
                Trace.Warn("snapshots: " + dir + " walked " + landmarks + " landmark(s) to ZERO "
                    + "TerrainPathConnects — GenerateRailLayout and GenerateRoadLayout have no "
                    + "captured endpoints and fall back to the 1-ulp composition (PORT-STATUS D.1)");
                return;
            }

            var tally = landmarks + "/" + with + "/" + total;
            if (tally == _lastConnectTally) return;
            _lastConnectTally = tally;
            Trace.Log("snapshots: " + dir + " — " + landmarks + " landmark(s), " + with
                + " with TerrainPathConnects, " + total + " world connect position(s)");
        }

        /// landmarks/with-connects/total, so the per-snapshot log fires on change only.
        private static string _lastConnectTally;

        private static Dictionary<string, object> Placed(string name, Transform transform) =>
            new Dictionary<string, object>
            {
                { "name", name },
                { "position", Xyz(transform.position) },
                { "rotation", new[] { transform.rotation.x, transform.rotation.y, transform.rotation.z, transform.rotation.w } },
                { "scale", Xyz(transform.lossyScale) },
            };

        private static int EnvironmentVolumeCount()
        {
            try
            {
                return UnityEngine.Object.FindObjectsByType(typeof(EnvironmentVolume),
                    FindObjectsInactive.Include, FindObjectsSortMode.None).Length;
            }
            catch { return -1; }
        }

        private static readonly FieldInfo ObbBounds =
            typeof(MonumentInfo).GetField("obbBounds", BindingFlags.Instance | BindingFlags.NonPublic);

        // TerrainPath's landmark lists are internal to Assembly-CSharp.
        private static T Field<T>(TerrainPath path, string field) where T : class =>
            typeof(TerrainPath)
                .GetField(field, BindingFlags.Instance | BindingFlags.NonPublic)
                ?.GetValue(path) as T;

        /// <summary>
        /// The native generators take TerrainMeta.Position/Size verbatim, and neither is derivable
        /// from the .map file or from World — they come from the scene's terrain transform.
        /// </summary>
        private static void WriteTerrain()
        {
            if (_terrainWritten) return;
            _terrainWritten = true;

            Trace.WriteJson("terrain.json", new Dictionary<string, object>
            {
                { "position", Xyz(TerrainMeta.Position) },
                { "size", Xyz(TerrainMeta.Size) },
                { "oneOverSize", Xyz(TerrainMeta.OneOverSize) },
                { "lootAxisAngle", TerrainMeta.LootAxisAngle },
                { "biomeAxisAngle", TerrainMeta.BiomeAxisAngle },
                { "oceanLevel", WaterSystem.OceanLevel },
                { "res", new Dictionary<string, object>
                    {
                        { "height", Res(TerrainMeta.HeightMap) },
                        { "biome", Res(TerrainMeta.BiomeMap) },
                        { "topology", Res(TerrainMeta.TopologyMap) },
                        { "splat", Res(TerrainMeta.SplatMap) },
                        { "water", Res(TerrainMeta.WaterMap) },
                        { "alpha", Res(TerrainMeta.AlphaMap) },
                    }
                },
            });
        }

        // TerrainMap.res is internal to Assembly-CSharp.
        private static object Res(TerrainMap map) =>
            map == null
                ? null
                : typeof(TerrainMap)
                    .GetField("res", System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic)
                    ?.GetValue(map);

        private static float[] Xyz(UnityEngine.Vector3 v) => new[] { v.x, v.y, v.z };
    }
}
