using System;
using System.Collections.Generic;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The scene state behind every environment-volume gate, plus the answers the game gave.
    ///
    /// Three separately-reported blockers — GenerateDungeonGrid @49, PlaceCliffs @109 and
    /// PlaceDecorUniform "Cliffs Jutting" @117 — are one missing input. The chain is:
    ///
    ///   Prefab.ApplyEnvironmentVolumeChecks(pos, rot, scale)   [per EnvironmentVolumeCheck attribute]
    ///   Transform.CheckEnvironmentVolumes(pos, rot, scale, type) [per EnvironmentVolume component]
    ///     -> EnvironmentManager.Check(obb, type)
    ///     -> Physics.OverlapBoxNonAlloc(obb.position, obb.extents, buf, obb.rotation, 262144, Collide)
    ///     -> any hit whose GameObject has an EnvironmentVolume with (Type &amp; type) != 0
    ///
    /// The CHECK side is already on disk (decor.json's `environmentVolumeChecks`). The VOLUME side is
    /// not, and it is *derived* state rather than runtime-only: World.AddPrefab does
    /// `if (!Cached) SpawnPrefab(...)`, so every prefab placed at an earlier order is really
    /// instantiated with its colliders. The volume set at any order is therefore a function of
    /// prefabs.json — but nothing offline knows which prefabs carry volumes, in what shape, or where
    /// the collider sits relative to the placement. That is what this dumps.
    ///
    /// Two files, on the DungeonDump pattern, because they have different lifetimes and different
    /// jobs:
    ///
    /// - <b>env_volumes.json</b> is the generative input: the scene's volume set, DELTA-encoded. Each
    ///   record holds only the volumes that appeared since the previous record, so the set at
    ///   sequence S is the union of every `added` list up to S. Nothing destroys a volume during
    ///   generation, and `removed` exists to make that an observation rather than an assumption.
    /// - <b>env_volume_checks.json</b> is the cross-check oracle: every call at the three levels of
    ///   the chain with its inputs and its boolean answer. An offline OBB-vs-collider test that
    ///   reproduces every `EnvironmentManager.Check` row against `env_volumes.json` is proven, not
    ///   argued — the self-validating-oracle pattern in BIT-EXACT-METHOD §3.
    ///
    /// Both are keyed by a single global `seq`, so a check that lands mid-stage is unambiguously
    /// paired with the volume set that existed when it ran. That matters: PlaceCliffs @109 issues 5
    /// checks against 4 AddPrefabs, so the set changes underneath its own stage.
    ///
    /// The live set is maintained from Awake/OnEnable rather than rescanned, because a rescan per
    /// spawned prefab is quadratic and order 115 spawns 500 of them. `Resources.FindObjectsOfTypeAll`
    /// is used at stage boundaries only, as an audit that the registry did not miss anything.
    ///
    /// Build note: `EnvironmentManager.Check(OBB, EnvironmentType)` was rewritten between the
    /// older `rustserver` install and the current steamcmd build — old is
    /// `(Get(obb) &amp; type) != 0` over GamePhysics.OverlapOBB, new is a direct OverlapBoxNonAlloc with
    /// an early return. Same query, same mask, same trigger interaction; OR-then-mask and
    /// any-match agree for every input, so the port is build-independent. `EnvironmentVolumeCheck`
    /// and `EnvironmentVolumeCheckEx` are byte-identical between the two.
    ///
    /// MAPX_ENV_VOLUME_DUMP=1 enables it.
    /// </summary>
    internal static class EnvironmentVolumeDump
    {
        /// The scene's EnvironmentVolumes in discovery order. Never pruned — a destroyed volume is
        /// reported through `removed` instead, so the delta encoding stays a pure union.
        private static readonly List<EnvironmentVolume> _live = new List<EnvironmentVolume>();
        private static readonly HashSet<int> _liveIds = new HashSet<int>();
        /// Index into _live of the first volume not yet emitted in a snapshot record.
        private static int _emitted;
        private static readonly HashSet<int> _reportedRemoved = new HashSet<int>();

        private static readonly List<object> _snapshots = new List<object>();
        private static readonly List<object> _checks = new List<object>();

        private static int _seq;
        private static int _order = -1;
        private static string _stage;
        private static bool _enabled;
        private static bool _dirty = true;
        /// Row counts at the last write of each file — see <see cref="Flush"/>.
        private static int _writtenSnapshots = -1;
        private static int _writtenChecks = -1;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_ENV_VOLUME_DUMP");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;

            var patched = 0;

            // The registry. Awake and OnEnable are both patched: a volume on a prefab instantiated
            // active fires both, one instantiated inactive fires only Awake, and a volume enabled
            // later fires only OnEnable. Adding is idempotent.
            patched += TryPatch(harmony, typeof(EnvironmentVolume), "Awake", null, nameof(VolumeLive));
            patched += TryPatch(harmony, typeof(EnvironmentVolume), "OnEnable", null, nameof(VolumeLive));
            if (patched == 0)
            {
                Trace.Warn("env volume dump: EnvironmentVolume.Awake/OnEnable not found — nothing to register");
                return;
            }

            // The chokepoint. Every path in the chain bottoms out here, so one postfix is the whole
            // boolean oracle; the two above it are recorded for stage-level attribution only.
            var check = AccessTools.Method(typeof(EnvironmentManager), "Check", new[] { typeof(OBB), typeof(EnvironmentType) });
            if (check == null)
            {
                Trace.Warn("env volume dump: EnvironmentManager.Check(OBB, EnvironmentType) not found");
                return;
            }
            try
            {
                harmony.Patch(check, null, new HarmonyMethod(AccessTools.Method(typeof(EnvironmentVolumeDump), nameof(CheckPostfix))));
            }
            catch (Exception ex)
            {
                Trace.Warn("env volume dump: cannot patch EnvironmentManager.Check — " + ex.Message);
                return;
            }

            TryPatch(harmony, typeof(Prefab), "ApplyEnvironmentVolumeChecks", null, nameof(ApplyPostfix));
            TryPatch(harmony, typeof(EnvironmentVolumeEx), "CheckEnvironmentVolumes",
                new[] { typeof(Transform), typeof(Vector3), typeof(Quaternion), typeof(Vector3), typeof(EnvironmentType) },
                nameof(TransformPostfix));

            _enabled = true;
            Trace.Log("env volume dump: enabled");
        }

        private static int TryPatch(Harmony harmony, Type type, string name, Type[] signature, string postfix)
        {
            var target = signature == null
                ? AccessTools.Method(type, name)
                : AccessTools.Method(type, name, signature);
            if (target == null)
            {
                Trace.Warn("env volume dump: " + type.Name + "." + name + " not found");
                return 0;
            }
            try
            {
                harmony.Patch(target, null, new HarmonyMethod(AccessTools.Method(typeof(EnvironmentVolumeDump), postfix)));
                return 1;
            }
            catch (Exception ex)
            {
                Trace.Warn("env volume dump: cannot patch " + type.Name + "." + name + " — " + ex.Message);
                return 0;
            }
        }

        // ---------------------------------------------------------------- registry

        private static void VolumeLive(EnvironmentVolume __instance)
        {
            if (!_enabled || __instance == null) return;
            try
            {
                if (!_liveIds.Add(__instance.GetInstanceID())) return;
                _live.Add(__instance);
                _dirty = true;
            }
            catch (Exception e) { Trace.Warn("env volume dump: register — " + e.Message); }
        }

        // ---------------------------------------------------------------- stage boundaries

        /// <summary>
        /// ProceduralComponent boundaries only — the same guard, and the same reason, as
        /// <see cref="Snapshots"/>.Dump: StagePatches also patches the MonumentNode and
        /// ProceduralObject tiers, and the unseeded object tier fires ~6 900 times at size 4500.
        /// Auditing and flushing on each of those cost ~15 s per call once env_volume_checks.json
        /// reached 187 MB, which is what killed the 4500 capture of 2026-09-02 — it was ~29 hours
        /// from finishing when its 60-minute timeout stopped it.
        ///
        /// Nothing is lost from the data: <see cref="Snapshot"/> is delta-encoded off _dirty, so a
        /// volume registered during a ProceduralObject.Process is still emitted at the enclosing
        /// stage's boundary. Only the attribution to an individual object goes, and no consumer
        /// reads it.
        /// </summary>
        internal static void StageStarted(string stage, int order, bool component)
        {
            if (!_enabled || !component) return;
            _order = order;
            _stage = stage;
            Audit();
            Snapshot("in");
        }

        internal static void StageFinished(string stage, bool component)
        {
            if (!_enabled || !component || _order < 0) return;
            Audit();
            Snapshot("out");
            Flush();
            _order = -1;
        }

        /// <summary>
        /// Registry versus the scene, at stage boundaries only.
        ///
        /// A volume the registry missed would silently shrink the offline volume set and turn a real
        /// rejection into an acceptance — the exact shape of the cliff_jutting bug this dump exists
        /// to settle — so it must fail loudly rather than quietly under-report. Missed volumes are
        /// adopted, and the discrepancy is logged.
        /// </summary>
        private static void Audit()
        {
            try
            {
                var found = 0;
                var adopted = 0;
                foreach (EnvironmentVolume volume in Resources.FindObjectsOfTypeAll(typeof(EnvironmentVolume)))
                {
                    if (volume == null) continue;
                    // Prefab templates live outside any scene and are never queried by PhysX.
                    if (!volume.gameObject.scene.IsValid()) continue;
                    found++;
                    if (!_liveIds.Add(volume.GetInstanceID())) continue;
                    _live.Add(volume);
                    _dirty = true;
                    adopted++;
                }
                if (adopted > 0)
                    Trace.Warn("env volume dump: audit adopted " + adopted + " volume(s) the Awake/OnEnable registry missed at order "
                        + _order + " (" + found + " in scene, " + _live.Count + " known)");

                foreach (var volume in _live)
                    if (volume == null) _dirty = true;
            }
            catch (Exception e) { Trace.Warn("env volume dump: audit — " + e.Message); }
        }

        // ---------------------------------------------------------------- snapshots

        /// <summary>
        /// Emits the volumes added since the previous record. Nothing is written when the set has
        /// not moved — a record per stage boundary regardless would be 91 copies of the same list.
        /// </summary>
        private static void Snapshot(string phase)
        {
            if (!_dirty) return;

            try
            {
                var added = new List<object>();
                for (var i = _emitted; i < _live.Count; i++)
                {
                    var record = VolumeOf(_live[i]);
                    if (record != null) added.Add(record);
                }
                _emitted = _live.Count;

                var removed = new List<object>();
                for (var i = 0; i < _live.Count; i++)
                    if (_live[i] == null && _reportedRemoved.Add(i)) removed.Add(i);

                _snapshots.Add(new Dictionary<string, object>
                {
                    { "seq", _seq++ },
                    { "order", _order },
                    { "stage", _stage },
                    { "phase", phase },
                    { "total", _live.Count },
                    { "added", added },
                    { "removed", removed },
                });
                _dirty = false;
            }
            catch (Exception e) { Trace.Warn("env volume dump: snapshot — " + e.Message); }
        }

        /// <summary>
        /// One volume, as PhysX sees it.
        ///
        /// The overlap runs against the volume's *collider*, not against Center/Size: UpdateTrigger
        /// takes whatever Collider is already on the GameObject and only writes Center/Size into it
        /// when that collider is a BoxCollider. A sphere, capsule or mesh collider therefore keeps
        /// its own authored shape and the component's Center/Size are dead data — which is why the
        /// collider is dumped in full rather than assumed to be a box.
        ///
        /// `layer` decides whether the volume is visible to the query at all (mask 262144 = layer 18)
        /// and `isTrigger` whether QueryTriggerInteraction.Collide is doing the work; both are
        /// recorded rather than assumed so an offline filter can be justified from the data.
        /// </summary>
        private static Dictionary<string, object> VolumeOf(EnvironmentVolume volume)
        {
            if (volume == null) return null;
            var transform = volume.transform;
            var record = new Dictionary<string, object>
            {
                { "id", volume.GetInstanceID() },
                { "name", volume.gameObject.name },
                { "root", transform.root != null ? transform.root.name : null },
                { "type", volume.Type.ToString() },
                { "typeValue", (int)volume.Type },
                { "center", PrefabRules.V(volume.Center) },
                { "size", PrefabRules.V(volume.Size) },
                { "position", PrefabRules.V(transform.position) },
                { "rotation", PrefabRules.Q(transform.rotation) },
                { "lossyScale", PrefabRules.V(transform.lossyScale) },
                { "layer", volume.gameObject.layer },
                { "activeInHierarchy", volume.gameObject.activeInHierarchy },
                { "enabled", volume.enabled },
                { "spatialVolumeShape", volume.SpatialVolumeShape.ToString() },
                { "isDynamic", volume.IsDynamic },
            };

            // volume.trigger is only assigned once Awake has run; GetComponent is what Awake itself
            // uses, and it answers for a volume adopted by the audit before its Awake fired.
            var collider = volume.trigger != null ? volume.trigger : volume.GetComponent<Collider>();
            record["collider"] = ColliderOf(collider);
            return record;
        }

        private static Dictionary<string, object> ColliderOf(Collider collider)
        {
            if (collider == null) return null;
            var record = new Dictionary<string, object>
            {
                { "kind", collider.GetType().Name },
                { "isTrigger", collider.isTrigger },
                { "enabled", collider.enabled },
                // World-space AABB. Redundant with the shape below, and the point: it is the cheapest
                // check that an offline reconstruction of the shape landed in the right place.
                { "boundsCenter", PrefabRules.V(collider.bounds.center) },
                { "boundsExtents", PrefabRules.V(collider.bounds.extents) },
            };

            if (collider is BoxCollider box)
            {
                record["center"] = PrefabRules.V(box.center);
                record["size"] = PrefabRules.V(box.size);
            }
            else if (collider is SphereCollider sphere)
            {
                record["center"] = PrefabRules.V(sphere.center);
                record["radius"] = sphere.radius;
            }
            else if (collider is CapsuleCollider capsule)
            {
                record["center"] = PrefabRules.V(capsule.center);
                record["radius"] = capsule.radius;
                record["height"] = capsule.height;
                record["direction"] = capsule.direction;
            }
            else if (collider is MeshCollider mesh)
            {
                record["convex"] = mesh.convex;
                record["mesh"] = mesh.sharedMesh != null ? mesh.sharedMesh.name : null;
                record["vertexCount"] = mesh.sharedMesh != null ? (object)mesh.sharedMesh.vertexCount : null;
            }
            return record;
        }

        // ---------------------------------------------------------------- the boolean oracle

        /// <summary>
        /// One EnvironmentManager.Check, with the OBB exactly as PhysX received it.
        ///
        /// `position`/`extents`/`rotation` are the three arguments of OverlapBoxNonAlloc and are
        /// dumped verbatim rather than as the (pos, rot, scale, Center, Size) that produced them: the
        /// point of this file is to score the *overlap test*, and re-deriving the OBB offline would
        /// fold an OBB-construction bug into the overlap result.
        /// </summary>
        private static void CheckPostfix(OBB obb, EnvironmentType type, bool __result)
        {
            if (!_enabled) return;
            try
            {
                // A check may land mid-stage, after the stage's own AddPrefab spawned new volumes.
                Snapshot("check");
                _checks.Add(new Dictionary<string, object>
                {
                    { "seq", _seq++ },
                    { "order", _order },
                    { "stage", _stage },
                    { "kind", "EnvironmentManager.Check" },
                    { "position", PrefabRules.V(obb.position) },
                    { "extents", PrefabRules.V(obb.extents) },
                    { "rotation", PrefabRules.Q(obb.rotation) },
                    { "type", type.ToString() },
                    { "typeValue", (int)type },
                    { "volumes", _live.Count },
                    { "result", __result },
                });
            }
            catch (Exception e) { Trace.Warn("env volume dump: check — " + e.Message); }
        }

        /// <summary>
        /// Prefab.ApplyEnvironmentVolumeChecks — the placer-level answer. `false` is a rejection, and
        /// the rejection must land BEFORE the placement record and before the terrain modifiers, so
        /// this row is what a port's site loop is scored against.
        /// </summary>
        private static void ApplyPostfix(Prefab __instance, Vector3 pos, Quaternion rot, Vector3 scale, bool __result)
        {
            if (!_enabled) return;
            try
            {
                _checks.Add(new Dictionary<string, object>
                {
                    { "seq", _seq++ },
                    { "order", _order },
                    { "stage", _stage },
                    { "kind", "Prefab.ApplyEnvironmentVolumeChecks" },
                    { "prefabId", __instance != null ? (object)__instance.ID : null },
                    { "prefabName", __instance != null ? __instance.Name : null },
                    { "position", PrefabRules.V(pos) },
                    { "rotation", PrefabRules.Q(rot) },
                    { "scale", PrefabRules.V(scale) },
                    { "result", __result },
                });
            }
            catch (Exception e) { Trace.Warn("env volume dump: apply — " + e.Message); }
        }

        /// <summary>Transform.CheckEnvironmentVolumes — GenerateDungeonGrid's gate, which calls it
        /// twice per candidate.</summary>
        private static void TransformPostfix(Transform transform, Vector3 pos, Quaternion rot, Vector3 scale, EnvironmentType type, bool __result)
        {
            if (!_enabled) return;
            try
            {
                _checks.Add(new Dictionary<string, object>
                {
                    { "seq", _seq++ },
                    { "order", _order },
                    { "stage", _stage },
                    { "kind", "Transform.CheckEnvironmentVolumes" },
                    { "transform", transform != null ? transform.name : null },
                    { "root", transform != null && transform.root != null ? transform.root.name : null },
                    { "position", PrefabRules.V(pos) },
                    { "rotation", PrefabRules.Q(rot) },
                    { "scale", PrefabRules.V(scale) },
                    { "type", type.ToString() },
                    { "typeValue", (int)type },
                    { "result", __result },
                });
            }
            catch (Exception e) { Trace.Warn("env volume dump: transform check — " + e.Message); }
        }

        /// Written per stage rather than once at the end: the volume-bearing stages run from order 35
        /// to 155 and the last of them is nearly the last thing worldgen does, so a run that dies in
        /// the decor placers must not take the dump with it.
        internal static void Flush()
        {
            if (!_enabled) return;
            // Only when it changed. The tier guard on StageStarted/StageFinished bounds how OFTEN
            // this is called (~92 times at size 4500, not ~7 100); this bounds how many BYTES each
            // call costs. env_volume_checks.json reaches 187 MB at 4500 and only 18 of those 92
            // boundaries change either file, so rewriting both unconditionally is ~15.7 GB of writes
            // to record nothing new. Both lists are append-only, so the count is a sufficient key.
            // TODO: the durable fix is append-only JSONL, which also changes the Rust parser.
            if (_snapshots.Count != _writtenSnapshots)
            {
                Trace.WriteJson("env_volumes.json", _snapshots);
                _writtenSnapshots = _snapshots.Count;
            }
            if (_checks.Count != _writtenChecks)
            {
                Trace.WriteJson("env_volume_checks.json", _checks);
                _writtenChecks = _checks.Count;
            }
        }
    }
}
