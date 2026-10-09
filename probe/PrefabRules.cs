using System;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The per-prefab placement rules, shared by <see cref="MonumentDump"/> and
    /// <see cref="DecorDump"/>.
    ///
    /// Both dumps answer the same question — "what does this prefab allow, and where" — for
    /// different placers, and the answer is the same set of attribute arrays either way. The parts
    /// that differ (MonumentInfo, pathConnects, dungeon entrances for monuments; sockets and cliff
    /// parameters for decor) stay in the callers.
    /// </summary>
    internal static class PrefabRules
    {
        /// A rule attribute is flat data — floats, an enum, and Vector3s that need one level to
        /// expand. Do NOT raise this. At 3 the walk follows each attribute's `prefabAttribute` back-
        /// reference into the whole library (8.6 MB of JSON for 15 prefabs); at 10 it reaches
        /// MonumentInfo.DungeonEntrance, a MonoBehaviour, and recurses through the live Unity object
        /// graph — that took the Mountains stage from 1.8ms to 312s.
        internal const int RuleDepth = 2;

        /// <summary>The attribute arrays every `Prefab.Apply*` reads, in dump-record key order.</summary>
        internal static readonly (string, Type)[] RuleTypes =
        {
            ("terrainFilters", typeof(TerrainFilter)),
            ("terrainAnchors", typeof(TerrainAnchor)),
            ("terrainChecks", typeof(TerrainCheck)),
            ("terrainModifiers", typeof(TerrainModifier)),
            ("terrainPlacements", typeof(TerrainPlacement)),
            ("waterChecks", typeof(WaterCheck)),
            ("decorComponents", typeof(DecorComponent)),
            ("environmentVolumeChecks", typeof(EnvironmentVolumeCheck)),
        };

        private static MethodInfo _findAll;

        /// <summary>Resolves `PrefabAttribute.Library.FindAll&lt;T&gt;(uint)`. Idempotent.</summary>
        internal static bool Init()
        {
            if (_findAll == null)
            {
                _findAll = AccessTools.Method(typeof(PrefabAttribute.Library), "FindAll", new[] { typeof(uint) });
                if (_findAll == null) Trace.Warn("prefab rules: PrefabAttribute.Library.FindAll<T>(uint) not found");
            }
            return _findAll != null;
        }

        /// <summary>
        /// From the prefab attribute library, not from components on the GameObject: every
        /// Apply*/Check* on Prefab reads `Attribute.FindAll&lt;T&gt;(ID)`, and the rules are not
        /// live components at all. Dumping GetComponentsInChildren instead returned empty arrays
        /// for all four rule types on all 82 prefabs, which is what gave it away.
        /// </summary>
        internal static List<object> Attributes(Prefab prefab, Type type)
        {
            var result = new List<object>();
            if (prefab?.Attribute == null || _findAll == null) return result;

            var found = _findAll.MakeGenericMethod(type).Invoke(prefab.Attribute, new object[] { prefab.ID });
            foreach (var attribute in (Array)found)
            {
                var entry = FieldWalker.Deep(attribute, RuleDepth);
                // Same two registry back-references AssetRuleSweep.Attributes drops, same reason.
                // At RuleDepth they bottom out as a `$depth` stub rather than expanding, which
                // reads as harmless: on traces/1000-12345-mods that is 5.8M stubs, 661 MB of a
                // 662 MB dungeonrules.json. No `$budget` marker in any capture — size, not loss.
                entry.Remove("prefabAttribute");
                entry.Remove("gameManager");
                entry["$type"] = attribute.GetType().Name;
                result.Add(entry);
            }
            return result;
        }

        /// <summary>The first attribute of <paramref name="type"/>, or null. For the singletons —
        /// PlaceCliffParameters, DecorSocketMale, DecorSocketFemale — that the callers read with
        /// `Attribute.Find`.</summary>
        internal static object Attribute(Prefab prefab, Type type)
        {
            var all = Attributes(prefab, type);
            return all.Count > 0 ? all[0] : null;
        }

        /// <summary>
        /// `TerrainFootprint`, the gate build 288 added to all five decor/cliff placers, or null.
        ///
        /// Hand-listed rather than walked: <see cref="FieldWalker.Deep"/>'s depth cap turns each
        /// Vector3 of `Ring` into a `$depth` marker, and Ring is the whole of the geometry.
        ///
        /// The two halves answer different questions and both are dumped. `RejectAboveGap > 0`
        /// decides whether the gate can reject a placement at all — it is documented as defaulting
        /// to 0, which disables rejection — and a `Ring` of at least two points decides whether
        /// `Fill` moves the height map. An attribute with neither is dormant and costs the port
        /// nothing.
        /// </summary>
        internal static Dictionary<string, object> TerrainFootprintOf(Prefab prefab)
        {
            var footprint = Raw(prefab, typeof(TerrainFootprint)) as TerrainFootprint;
            if (footprint == null) return null;

            var ring = new List<object>();
            if (footprint.Ring != null)
                foreach (var point in footprint.Ring) ring.Add(V(point));

            var runStarts = new List<object>();
            if (footprint.RunStarts != null)
                foreach (var start in footprint.RunStarts) runStarts.Add(start);

            var runClosed = new List<object>();
            if (footprint.RunClosed != null)
                foreach (var closed in footprint.RunClosed) runClosed.Add(closed);

            return new Dictionary<string, object>
            {
                { "ring", ring },
                { "center", V(footprint.Center) },
                { "runStarts", runStarts },
                { "runClosed", runClosed },
                { "fillOffset", footprint.FillOffset },
                { "maxFill", footprint.MaxFill },
                { "rejectAboveGap", footprint.RejectAboveGap },
                { "rimWidth", footprint.RimWidth },
                { "feather", footprint.Feather },
                { "opacity", footprint.Opacity },
                { "fillInterior", footprint.FillInterior },
                { "maxTiltDegrees", footprint.MaxTiltDegrees },
            };
        }

        /// <summary>The attribute object itself, for the callers that serialise it by hand.</summary>
        private static object Raw(Prefab prefab, Type type)
        {
            if (prefab?.Attribute == null || _findAll == null) return null;
            var found = (Array)_findAll.MakeGenericMethod(type).Invoke(prefab.Attribute, new object[] { prefab.ID });
            return found != null && found.Length > 0 ? found.GetValue(0) : null;
        }

        /// <summary>
        /// The identity and transform fields every placer reads before it applies anything.
        /// `localRotation` and `localScale` are the seeds of every candidate orientation, and the
        /// two priority fields are both dumped because `Prefab.PriorityCompare` (which drives
        /// BubbleSort) and the monument score use *different* fallbacks — see prefab/order.rs.
        /// </summary>
        internal static Dictionary<string, object> Identity(Prefab prefab, string loadedFrom, int count)
        {
            var go = prefab.Object;
            var transform = go != null ? go.transform : null;
            return new Dictionary<string, object>
            {
                { "id", prefab.ID },
                // How many elements of this id the folder's Prefab.Load returned. Records are still
                // deduped by id — the rest of a duplicate is identical — but the count is not.
                { "count", count },
                { "name", prefab.Name },
                { "folder", prefab.Folder },
                { "loadedFrom", loadedFrom },
                // PrefabPriority.Low when Parameters is absent — the same fallback the scoring uses.
                { "priority", prefab.Parameters != null ? (int)prefab.Parameters.Priority + 1 : (int)PrefabPriority.Low },
                { "hasParameters", prefab.Parameters != null },
                { "priorityRaw", prefab.Parameters != null ? (int)prefab.Parameters.Priority : (int)PrefabPriority.Default },
                { "spawnedCount", prefab.SpawnedCount },
                { "localPosition", V(transform != null ? transform.localPosition : Vector3.zero) },
                { "localRotation", Q(transform != null ? transform.localRotation : Quaternion.identity) },
                { "localScale", V(transform != null ? transform.localScale : Vector3.one) },
            };
        }

        /// <summary>
        /// Components, not attributes: CheckEnvironmentVolumes walks the hierarchy with
        /// GetComponentsInChildren, so FindAll cannot reach these and the attribute warmup is not
        /// involved. Fields are listed by hand rather than walked — EnvironmentVolume holds
        /// float4x4s and a Renderer, none of which the gate reads.
        /// </summary>
        internal static List<object> EnvironmentVolumes(GameObject go)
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
                    // OBB(Transform, Bounds) reads world position/rotation/lossyScale, not locals.
                    { "position", V(volume.transform.position) },
                    { "rotation", Q(volume.transform.rotation) },
                    { "lossyScale", V(volume.transform.lossyScale) },
                    { "activeInHierarchy", volume.gameObject.activeInHierarchy },
                });
            }
            return volumes;
        }

        /// <summary>The WaterBody a water check reads, resolved to scalars. `GetComponentInChildren`
        /// to match CheckPlacement, which skips inactive.</summary>
        internal static Dictionary<string, object> WaterBodyOf(GameObject go)
        {
            var water = go == null ? null : go.GetComponentInChildren(typeof(WaterBody)) as WaterBody;
            if (water == null) return null;
            return new Dictionary<string, object>
            {
                { "type", water.Type.ToString() },
                // Collider.bounds is native and only meaningful with the prefab loaded; the port
                // gets the resolved scalar instead.
                { "minWaterLevel", water.MinWaterLevel() },
                { "position", V(water.transform.position) },
                { "triggers", water.Triggers != null ? water.Triggers.Length : 0 },
            };
        }

        /// <summary>Prefab.Name is an asset path, a placed monument's GameObject name is sometimes
        /// that path and sometimes the bare prefab name — the stem is the only key the two share.</summary>
        internal static string Stem(string name)
        {
            if (string.IsNullOrEmpty(name)) return string.Empty;
            var slash = name.LastIndexOfAny(new[] { '/', '\\' });
            var stem = slash >= 0 ? name.Substring(slash + 1) : name;
            return stem.EndsWith(".prefab", StringComparison.Ordinal)
                ? stem.Substring(0, stem.Length - ".prefab".Length)
                : stem;
        }

        internal static Dictionary<string, object> V(Vector3 v) =>
            new Dictionary<string, object> { { "x", v.x }, { "y", v.y }, { "z", v.z } };

        internal static Dictionary<string, object> Q(Quaternion q) =>
            new Dictionary<string, object> { { "x", q.x }, { "y", q.y }, { "z", q.z }, { "w", q.w } };
    }
}
