using System;
using System.Collections.Generic;
using System.IO;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The oracle for ProcessProceduralObjects (order 173), AddToHeightMap half.
    ///
    /// AddToHeightMap.Apply walks a cell rectangle and samples a MeshCollider with a straight-down
    /// PhysX raycast:
    ///
    /// <code>
    /// Vector3 origin = new Vector3(DenormalizeX(normX), bounds.max.y, DenormalizeZ(normZ));
    /// flag = component.Raycast(new Ray(origin, Vector3.down), out var hitInfo, bounds.size.y);
    /// height = flag ? TerrainMeta.NormalizeY(hitInfo.point.y) : 0f;
    /// </code>
    ///
    /// A port needs three separate things to be right -- the mesh PathList.CreateMesh built, the
    /// raycast against it, and the map write -- and a layer diff scores only their composition.
    /// THIS DUMP BREAKS THE CIRCULARITY by recording, per object, BOTH the collider's mesh AND the
    /// per-cell hit results, giving three independent offline tests:
    ///
    ///   1. the port's generated mesh against the dumped vertices     (PathMeshTemplate.Generate)
    ///   2. the port's raycast over the DUMPED mesh against the hits  (PhysX ray-triangle)
    ///   3. the port's map write over the DUMPED hits                 (AddToHeightMap.Apply)
    ///
    /// Without (2) in isolation there is no distinguishing a mesh that is an ulp off from a raycast
    /// that is -- and PhysX is the one part of this that cannot be read out of a managed assembly,
    /// so it is the part that needs a designed oracle rather than a transcription.
    ///
    /// Water is ProceduralWaterTrace, which writes the same record layouts.
    ///
    /// SCOPE IT. 6907 AddToHeightMap objects at size 4500, each a few hundred cells, is millions of
    /// records. MAPX_PROCOBJ_TRACE takes a count -- the first N objects -- and 20 is enough to fit a
    /// transcription against.
    ///
    /// Little-endian raw IEEE bits throughout, no JSON: this is a ulp-scale question and
    /// Newtonsoft's float formatting is not something to stake a ulp on.
    /// </summary>
    internal static class ProceduralObjectTrace
    {
        private static bool _enabled;
        private static int _limit;
        private static int _seen;
        private static int _calls;
        /// Take every Nth object rather than the first N. See [ApplyPrefix].
        private static int _stride = 1;
        /// Records written, targeted or sampled — the index every file keys on.
        private static int _index;
        /// MAPX_PROCOBJ_AT: world (x, z) of objects to capture regardless of the stride, within
        /// half a metre. A port's residual names its objects; a stride sample mostly misses them.
        private static readonly List<Vector2> Targets = new List<Vector2>();

        private static readonly List<byte[]> Meshes = new List<byte[]>();
        private static readonly List<byte[]> Hits = new List<byte[]>();
        private static readonly List<byte[]> Scales = new List<byte[]>();
        private static readonly List<byte[]> Transforms = new List<byte[]>();
        private static readonly List<byte[]> Origins = new List<byte[]>();
        private static readonly List<byte[]> Barycentrics = new List<byte[]>();

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_PROCOBJ_TRACE");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;
            // "N" or "N/STRIDE" -- 20 keeps the size-1000 corpus reproducible, 24/300 spans 4500's
            // 6907 objects so the sample reaches the road and rail meshes.
            var parts = spec.Trim().Split('/');
            if (!int.TryParse(parts[0], out _limit) || _limit <= 0) _limit = 20;
            if (parts.Length < 2 || !int.TryParse(parts[1], out _stride) || _stride <= 0) _stride = 1;
            var at = Environment.GetEnvironmentVariable("MAPX_PROCOBJ_AT") ?? "";
            foreach (var pair in at.Split(new[] { ';' }, StringSplitOptions.RemoveEmptyEntries))
            {
                var xz = pair.Split(',');
                if (xz.Length == 2
                    && float.TryParse(xz[0], System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out var x)
                    && float.TryParse(xz[1], System.Globalization.NumberStyles.Float, System.Globalization.CultureInfo.InvariantCulture, out var z))
                    Targets.Add(new Vector2(x, z));
            }

            // NO HARMONY PATCH OF ITS OWN. Two were tried -- AddToHeightMap.Apply, then
            // AddToHeightMap.Process -- and both installed cleanly, logged "enabled", and never
            // fired, while StagePatches' own prefix on that same Process recorded 169 calls for the
            // type in the same run. Rather than keep guessing at why a second patch on an
            // already-patched method does not compose here, this is driven from the hook that is
            // demonstrably bound: StagePatches.StagePrefix calls Observe. PROBE-RUNBOOK §D is the
            // same lesson from MonumentScoreTrace -- prefer the anchor you can prove fires.
            _enabled = true;
            Trace.Log("procobj: enabled (" + _limit + " AddToHeightMap objects, every "
                      + _stride + ", plus " + Targets.Count + " targeted)");
        }

        /// <summary>
        /// Runs BEFORE the game's Apply, so the height map is the one Apply is about to read and the
        /// collider is in the state it is about to sample. Re-executing the loop rather than
        /// transpiling it is the PlacementMatrixDump pattern: it is a pure function of the collider
        /// and the terrain, so it cannot desync the way an IL anchor can.
        /// </summary>
        private static int _observed;
        private static readonly HashSet<string> SeenTypes = new HashSet<string>();

        internal static void Observe(object instance)
        {
            if (!_enabled) return;
            _observed++;
            // Records what actually arrives, because two rounds of "the hook did not fire" were
            // spent inferring the cause from an absence. If the cast below keeps failing while
            // stages.jsonl shows AddToHeightMap records, the answer is in this set.
            if (instance != null && SeenTypes.Count < 40) SeenTypes.Add(instance.GetType().FullName);
            var target = instance as AddToHeightMap;
            if (target == null) return;
            ApplyPrefix(target);
        }

        private static void ApplyPrefix(AddToHeightMap __instance)
        {
            if (!_enabled) return;
            // Counted BEFORE the limit, and reported at flush. "0 objects" and "the hook never
            // fired" are the same output otherwise, and the first version of this dump spent a
            // whole capture looking like the former while being the latter.
            _calls++;
            // STRIDE, not the first N. The objects arrive in creation order: every decor placer runs
            // before GenerateRailMeshes @167 and GenerateRoadMeshes @169, so at 4500 the first
            // several thousand are decor rocks and a first-N sample cannot contain a single road
            // mesh. Those are the identity-transform case and the only ones that separate "our
            // triangle test is wrong" from "our handling of scaled meshes is wrong" -- every object
            // in the size-1000 corpus carries a DecorScale of 0.75-0.93.
            var p = __instance.transform.position;
            var targeted = false;
            foreach (var t in Targets)
                if (Mathf.Abs(t.x - p.x) < 0.5f && Mathf.Abs(t.y - p.z) < 0.5f) { targeted = true; break; }
            if (!targeted)
            {
                if (_calls % _stride != 0) return;
                if (_seen >= _limit) return;
                _seen++;
            }
            var index = _index++;
            try
            {
                var collider = __instance.GetComponent<Collider>();
                if (collider == null) return;
                WriteMesh(index, __instance.gameObject, collider);
                WriteScales(index, __instance.gameObject);
                WriteTransforms(index, __instance.gameObject);
                WriteHits(index, collider);
            }
            catch (Exception e) { Trace.Warn("procobj " + index + ": " + e.Message); }
        }

        /// <summary>
        /// One mesh record:
        ///   int32  index
        ///   int32  nameLength, UTF8 name
        ///   int32  colliderKind (0 mesh, 1 box, 2 other)
        ///   float3 position, float4 rotation (xyzw), float3 lossyScale
        ///   float16 localToWorldMatrix, float16 worldToLocalMatrix   (ROW-MAJOR, m[row,col])
        ///   float3 colliderBoundsMin, float3 colliderBoundsMax
        ///   int32  vertexCount, int32 indexCount
        ///   float3 * vertexCount   (mesh-local, exactly as sharedMesh holds them)
        ///   int32  * indexCount
        ///
        /// Collider bounds are dumped rather than left to be derived: Collider.bounds is PhysX's
        /// actor AABB and may be inflated relative to a plain AABB over the transformed vertices.
        /// Apply's whole i/j loop range comes off it, so a port that recomputes it can walk a
        /// different rectangle and mismatch on cells the game never visited.
        /// </summary>
        private static void WriteMesh(int index, GameObject go, Collider collider) =>
            Meshes.Add(MeshRecord(index, go, collider));

        /// The record [WriteMesh] stores, for ProceduralWaterTrace to write in the same layout.
        internal static byte[] MeshRecord(int index, GameObject go, Collider collider)
        {
            using (var stream = new MemoryStream())
            using (var w = new BinaryWriter(stream))
            {
                w.Write(index);
                var name = System.Text.Encoding.UTF8.GetBytes(go.name ?? "");
                w.Write(name.Length);
                w.Write(name);

                var mesh = collider as MeshCollider;
                w.Write(mesh != null ? 0 : (collider is BoxCollider ? 1 : 2));

                var t = go.transform;
                // Kept for diagnostics only. DO NOT COMPOSE A MATRIX FROM THESE: rotation and
                // lossyScale are decompositions of the world matrix, not the transform's inputs, and
                // the captured objects show it -- an authored scale of 0.9 reads back as
                // (0.9000000357627869, 0.8999999761581421, 0.9000000357627869). Rebuilding a
                // localToWorld from that triple is the exact fault that cost the Mountains residual
                // 470 height bytes; see worldgen/src/formats/placementmatrix.rs.
                Xyz(w, t.position);
                w.Write(t.rotation.x); w.Write(t.rotation.y); w.Write(t.rotation.z); w.Write(t.rotation.w);
                Xyz(w, t.lossyScale);

                // THE ANSWER, not its inputs. Unity composes these itself and PhysX queries against
                // them, so a reader transforms the ray with worldToLocal and the hit back with
                // localToWorld and never decomposes anything. ROW-MAJOR m[row,col] -- NOT Unity's
                // own Matrix4x4[int] indexer, which is column-major, and a reader that gets this
                // wrong transposes the rotation and still parses.
                Matrix(w, t.localToWorldMatrix);
                Matrix(w, t.worldToLocalMatrix);

                Xyz(w, collider.bounds.min);
                Xyz(w, collider.bounds.max);

                var shared = mesh != null ? mesh.sharedMesh : null;
                if (shared == null)
                {
                    w.Write(0);
                    w.Write(0);
                }
                else
                {
                    var vertices = shared.vertices;
                    var indices = shared.triangles;
                    w.Write(vertices.Length);
                    w.Write(indices.Length);
                    foreach (var v in vertices) Xyz(w, v);
                    foreach (var i in indices) w.Write(i);
                }
                return stream.ToArray();
            }
        }

        /// <summary>
        /// One hits record:
        ///   int32 index, int32 x0, int32 x1, int32 z0, int32 z1
        ///   then (x1-x0+1)*(z1-z0+1) entries in Apply's own order (z outer, x inner):
        ///     byte hit, float hitPointY   (hitPointY is 0 and meaningless when hit == 0)
        ///
        /// hitInfo.point.y raw, not NormalizeY of it: the normalisation is managed arithmetic the
        /// port already has, and keeping it out leaves the PhysX question on its own.
        ///
        /// Index and Coordinate are called on the game's own map rather than reimplemented here --
        /// Apply calls them, and a reimplementation is one more thing that can be an ulp off in a
        /// file whose purpose is to be ground truth.
        /// </summary>
        private static void WriteHits(int index, Collider collider)
        {
            var map = TerrainMeta.HeightMap;
            var bounds = collider.bounds;
            var x0 = map.Index(TerrainMeta.NormalizeX(bounds.min.x));
            var x1 = map.Index(TerrainMeta.NormalizeX(bounds.max.x));
            var z0 = map.Index(TerrainMeta.NormalizeZ(bounds.min.z));
            var z1 = map.Index(TerrainMeta.NormalizeZ(bounds.max.z));

            // THE ORIGINS THE GAME ACTUALLY CAST FROM, not the loop bounds they came from.
            //
            // A port has to rebuild `DenormalizeX(Coordinate(j))` to know where to cast, and at size
            // 1000 that is a number near 500 where one f32 ulp is 6.1e-5. The whole world-to-vertex
            // transform then subtracts two such numbers to land near the mesh, so half an ulp in the
            // origin survives into the hit as ~3e-5 of y — which is the size of the residual, and it
            // moves with the object's POSITION rather than with its mesh. Two objects sharing a mesh
            // exactly scored `far 265` and `far 0`.
            //
            // One array per axis rather than one origin per cell: the origin is separable, so this
            // is (nx + nz) floats instead of nx*nz. Same reasoning as placement-matrices.json —
            // dump the argument, do not re-derive it. See capture-args-before-transcribing.
            using (var ostream = new MemoryStream())
            using (var ow = new BinaryWriter(ostream))
            {
                ow.Write(index);
                ow.Write(x0); ow.Write(x1); ow.Write(z0); ow.Write(z1);
                ow.Write(bounds.max.y);
                ow.Write(bounds.size.y);
                for (var j = x0; j <= x1; j++)
                    ow.Write(TerrainMeta.DenormalizeX(map.Coordinate(j)));
                for (var i = z0; i <= z1; i++)
                    ow.Write(TerrainMeta.DenormalizeZ(map.Coordinate(i)));
                Origins.Add(ostream.ToArray());
            }

            using (var stream = new MemoryStream())
            using (var w = new BinaryWriter(stream))
            using (var bstream = new MemoryStream())
            using (var bw = new BinaryWriter(bstream))
            {
                w.Write(index);
                w.Write(x0); w.Write(x1); w.Write(z0); w.Write(z1);
                bw.Write(index);
                bw.Write(x0); bw.Write(x1); bw.Write(z0); bw.Write(z1);
                for (var i = z0; i <= z1; i++)
                {
                    var normZ = map.Coordinate(i);
                    for (var j = x0; j <= x1; j++)
                    {
                        var normX = map.Coordinate(j);
                        var origin = new Vector3(TerrainMeta.DenormalizeX(normX), bounds.max.y,
                                                 TerrainMeta.DenormalizeZ(normZ));
                        RaycastHit info;
                        var hit = collider.Raycast(new Ray(origin, Vector3.down), out info, bounds.size.y);
                        w.Write(hit ? (byte)1 : (byte)0);
                        w.Write(hit ? info.point.y : 0f);

                        // PHYSX'S OWN INTERMEDIATES, which decompose the residual.
                        //
                        // hit.point alone scores the whole chain at once — transform, triangle test
                        // and reconstruction — so a miss cannot say which part is wrong. RaycastHit
                        // exposes the triangle PhysX chose and the u/v it solved, which are exactly
                        // the two values `intersectRayTriangle` returns. With them: a differing
                        // triangleIndex is selection, a matching triangle with differing u/v is the
                        // transform or the triangle test, and matching u/v with a differing point is
                        // the reconstruction. Same reasoning as procobj-meshes.bin breaking the
                        // mesh/raycast/write circularity one level up.
                        //
                        // barycentricCoordinate is (1-u-v, u, v) for a mesh hit.
                        bw.Write(hit ? info.triangleIndex : -1);
                        var bary = hit ? info.barycentricCoordinate : Vector3.zero;
                        bw.Write(bary.x); bw.Write(bary.y); bw.Write(bary.z);
                        // The normal is the cooked triangle's own plane. If the mesh PhysX holds is
                        // the mesh we dumped, this equals the normal of the source triangle at
                        // triangleIndex; if Unity's cooking welded or moved a vertex, it does not.
                        // That is the one term left once the triangle, the u/v and the pose are all
                        // accounted for. Full point, not just y, for the same reason.
                        var n = hit ? info.normal : Vector3.zero;
                        bw.Write(n.x); bw.Write(n.y); bw.Write(n.z);
                        var pt = hit ? info.point : Vector3.zero;
                        bw.Write(pt.x); bw.Write(pt.y); bw.Write(pt.z);
                    }
                }
                Hits.Add(stream.ToArray());
                Barycentrics.Add(bstream.ToArray());
            }
        }

        /// <summary>
        /// One scale record, in its OWN file:
        ///   int32  index
        ///   int32  depth — this transform, then each ancestor up to the root
        ///   float3 * depth   localScale, nearest first
        ///
        /// Its own file, not extra fields on the mesh record, on purpose: `procobj-meshes.bin` has
        /// no header and is parsed positionally, so appending to it would make
        /// `traces/1000-12345-procobj` unreadable and destroy the A/B this capture exists to run.
        /// A reader that does not know about this file is unaffected by it.
        ///
        /// WHY: the mesh record's `lossyScale` is a decomposition of the world matrix, and
        /// `worldgen/src/unity/procobj/raycast.rs` bakes it into the cooked vertices — where every
        /// captured object is an authored 0.9 that reads back as 0.9000000357627869 on two axes.
        /// `localScale` is the transform's own input and is exact. The product up the chain is the
        /// world scale PhysX cooks with; dumping the chain rather than the product leaves the
        /// multiply order to the reader, which is the part that can differ by an ulp.
        ///
        /// Same readback artefact as the Mountains residual (470 height bytes) and
        /// `placement-matrices.json` — third consumer found, per capture-args-before-transcribing.
        /// </summary>
        private static void WriteScales(int index, GameObject go)
        {
            var chain = new List<Vector3>();
            for (var t = go.transform; t != null; t = t.parent) chain.Add(t.localScale);

            using (var stream = new MemoryStream())
            using (var w = new BinaryWriter(stream))
            {
                w.Write(index);
                w.Write(chain.Count);
                foreach (var s in chain) Xyz(w, s);
                Scales.Add(stream.ToArray());
            }
        }

        /// <summary>
        /// One transform record, in its OWN file (same reasoning as WriteScales):
        ///   int32  index
        ///   int32  depth — this transform, then each ancestor up to the root
        ///   per level, nearest first:
        ///     float3  localPosition
        ///     float4  localRotation (xyzw)
        ///     float3  localScale
        ///     float16 localToWorldMatrix (ROW-MAJOR m[row,col])
        ///   then the leaf's competing world spellings:
        ///     float3 position,      float4 rotation          — Transform's own getters
        ///     float3 matrixPosition,float4 matrixRotation    — from localToWorldMatrix
        ///     float3 matrixLossyScale
        ///
        /// WHY: **Unity exposes no API for PhysX's `PxTransform` or `PxMeshScale`.** They are set
        /// inside the engine and cannot be read back, so a capture cannot record them directly. What
        /// it can record is every Unity-side value PhysX could have been handed, which is what
        /// actually discriminates.
        ///
        /// The residual is down to 1-2 ulp with every recorded input cleared (see docs/status/COVERAGE.md), so
        /// the remaining suspect is that the pose PhysX holds differs in its LAST BIT from
        /// `Transform.rotation`. `Transform` stores local TRS and derives the world rotation on
        /// demand; `Matrix4x4.rotation` derives it from the composed matrix by a different route, and
        /// the two need not agree to the bit. Recording both — plus the whole chain, so the reader
        /// can recompose in any order — is the only way to find out which one the engine used.
        /// Dumping the chain rather than a product leaves the multiply order to the reader, which is
        /// exactly the part that can differ by an ulp.
        /// </summary>
        private static void WriteTransforms(int index, GameObject go) =>
            Transforms.Add(TransformRecord(index, go));

        /// The record [WriteTransforms] stores, for ProceduralWaterTrace.
        internal static byte[] TransformRecord(int index, GameObject go)
        {
            var chain = new List<Transform>();
            for (var t = go.transform; t != null; t = t.parent) chain.Add(t);

            using (var stream = new MemoryStream())
            using (var w = new BinaryWriter(stream))
            {
                w.Write(index);
                w.Write(chain.Count);
                foreach (var t in chain)
                {
                    Xyz(w, t.localPosition);
                    Quat(w, t.localRotation);
                    Xyz(w, t.localScale);
                    Matrix(w, t.localToWorldMatrix);
                }
                var leaf = go.transform;
                var m = leaf.localToWorldMatrix;
                Xyz(w, leaf.position);
                Quat(w, leaf.rotation);
                Xyz(w, m.GetColumn(3));
                Quat(w, m.rotation);
                Xyz(w, m.lossyScale);
                return stream.ToArray();
            }
        }

        private static void Xyz(BinaryWriter w, Vector3 v)
        {
            w.Write(v.x); w.Write(v.y); w.Write(v.z);
        }

        private static void Quat(BinaryWriter w, Quaternion q)
        {
            w.Write(q.x); w.Write(q.y); w.Write(q.z); w.Write(q.w);
        }

        /// <summary>Row-major: m00 m01 m02 m03 m10 ... m33, row varying slowest.</summary>
        private static void Matrix(BinaryWriter w, Matrix4x4 m)
        {
            for (var row = 0; row < 4; row++)
                for (var col = 0; col < 4; col++)
                    w.Write(m[row, col]);
        }

        /// <summary>
        /// Flushed when ProcessProceduralObjects finishes rather than at Trace.Finish: a capture
        /// scoped to this stage is killed before WorldSerialization.Save, so a Finish-only write
        /// would produce nothing. Idempotent — a whole-pipeline run flushes once here and the later
        /// call is a no-op.
        /// </summary>
        internal static void StageFinished(string stageName)
        {
            // `_calls > 0` IS THE WHOLE FIX, and it cost three captures to find.
            //
            // ProcessProceduralObjects.Process runs TWICE. Once at order 1, before anything has been
            // placed, where WorldSetup.ProceduralObjects is empty and the loop body never runs; and
            // again at order 172, which is the real one — traces/1000-12345-procobj has both, with
            // the 169 AddToHeightMap records at orders 175..343 sitting between them.
            //
            // Flushing on the first wrote two empty files and set _flushed, so the real flush was a
            // no-op. Every "the hook never fired" symptom followed from that: the patch targets were
            // very likely fine all along, and the counters read 0 because they were read before the
            // work happened rather than after.
            if (_enabled && stageName == "ProcessProceduralObjects" && _calls > 0) Flush();
        }

        private static bool _flushed;

        internal static void Flush()
        {
            if (!_enabled || _flushed) return;
            _flushed = true;
            Trace.WriteBytes("procobj-meshes.bin", Concat(Meshes));
            Trace.WriteBytes("procobj-hits.bin", Concat(Hits));
            Trace.WriteBytes("procobj-scales.bin", Concat(Scales));
            Trace.WriteBytes("procobj-origins.bin", Concat(Origins));
            Trace.WriteBytes("procobj-bary.bin", Concat(Barycentrics));
            Trace.WriteBytes("procobj-transforms.bin", Concat(Transforms));
            Trace.Log("procobj: wrote " + Meshes.Count + " meshes, " + Hits.Count + " hit blocks, "
                      + Scales.Count + " scale chains, " + Transforms.Count + " transform chains, from "
                      + _calls + " AddToHeightMap.Process calls");
            // Reachable only from a Trace.Finish-time flush now that StageFinished requires
            // _calls > 0, so it means the stage genuinely never processed an object.
            if (_calls == 0)
                Trace.Warn("procobj: no AddToHeightMap objects processed. Observe saw " + _observed
                           + " instances, of types: " + string.Join(", ", SeenTypes));
        }

        internal static byte[] Concat(List<byte[]> parts)
        {
            var total = 0;
            foreach (var p in parts) total += p.Length;
            var all = new byte[total];
            var at = 0;
            foreach (var p in parts) { Buffer.BlockCopy(p, 0, all, at, p.Length); at += p.Length; }
            return all;
        }
    }
}
