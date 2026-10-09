using System;
using System.Collections.Generic;
using System.IO;
using System.Threading;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The oracle for ProcessProceduralObjects, AddToAlphaMap half — the sibling of
    /// ProceduralObjectTrace, which covers AddToHeightMap.
    ///
    /// AddToAlphaMap.Process is six lines and needs no PhysX:
    ///
    /// <code>
    /// OBB oBB = new OBB(base.transform, bounds);
    /// TerrainMeta.AlphaMap.ForEachParallel(oBB.GetPoint(-1,0,-1), .., delegate(int x, int z)
    /// {
    ///     TerrainMeta.AlphaMap.SetAlpha(x, z, 0f);
    /// });
    /// </code>
    ///
    /// The port has every line of that already. What it does not have is the OBB's transform: the
    /// component sits on a child GameObject inside a placed prefab, so its world pose is the
    /// prefab's placement composed with a prefab-local offset that lives only in the asset bundle.
    /// stages.jsonl records `bounds` and nothing else, which is why the stage errors rather than
    /// guessing.
    ///
    /// The four face points and the four Vector2i are dumped alongside the transform they are
    /// derived from, so "the OBB is wrong", "the Index calls are wrong" and "the rasteriser is
    /// wrong" stay three separately falsifiable claims. Same split as the height dump.
    ///
    /// UNGATED BY DEFAULT, unlike every other dump here. Size 4500 has four of these objects and a
    /// record is ~200 bytes, so the reason the other dumps are opt-in does not apply; MAPX_PROCOBJ_ALPHA=0
    /// turns it off. The schema is `worldgen/src/stages/proc_objects.rs::read_dump`, which was
    /// written against this file before it existed.
    /// </summary>
    internal static class ProceduralObjectAlpha
    {
        private static bool _enabled;
        private static int _calls;
        private static bool _flushed;

        private static readonly List<byte[]> Records = new List<byte[]>();

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_PROCOBJ_ALPHA");
            _enabled = string.IsNullOrEmpty(spec) || spec.Trim() != "0";
            if (_enabled) Trace.Log("procobj-alpha: enabled");
        }

        /// <summary>
        /// Driven from StagePatches.StagePrefix for the same reason the height half is: a second
        /// Harmony patch on an already-patched Process installed cleanly and never fired.
        ///
        /// `order` is the object's own stages.jsonl counter and `stageOrder` is the enclosing
        /// ProcessProceduralObjects record's — the two differ (173/174 inside 172 at size 1000) and
        /// the reader filters on the enclosing one.
        /// </summary>
        internal static void Observe(object instance, int order, int stageOrder)
        {
            if (!_enabled) return;
            var target = instance as AddToAlphaMap;
            if (target == null) return;
            _calls++;
            try { Write(target, order, stageOrder); }
            catch (Exception e) { Trace.Warn("procobj-alpha " + order + ": " + e.Message); }
        }

        /// <summary>
        /// One record; little-endian raw IEEE bits, no JSON, because this is a ulp-scale question:
        ///   int32   stageOrder, int32 order
        ///   int32   nameLength, UTF8 name
        ///   float3  transform.position, float4 transform.rotation (xyzw), float3 lossyScale
        ///   float3  bounds.center, float3 bounds.size        (size, NOT extents)
        ///   float12 GetPoint(-1,0,-1) (1,0,-1) (-1,0,1) (1,0,1)
        ///   int8    the four Vector2i, x then y
        ///   int32   SetAlpha call count
        /// </summary>
        private static void Write(AddToAlphaMap target, int order, int stageOrder)
        {
            var t = target.transform;
            var bounds = target.bounds;
            var obb = new OBB(t, bounds);
            var p0 = obb.GetPoint(-1f, 0f, -1f);
            var p1 = obb.GetPoint(1f, 0f, -1f);
            var p2 = obb.GetPoint(-1f, 0f, 1f);
            var p3 = obb.GetPoint(1f, 0f, 1f);

            using (var stream = new MemoryStream())
            using (var w = new BinaryWriter(stream))
            {
                w.Write(stageOrder);
                w.Write(order);
                var name = System.Text.Encoding.UTF8.GetBytes(target.gameObject.name ?? "");
                w.Write(name.Length);
                w.Write(name);

                Xyz(w, t.position);
                w.Write(t.rotation.x); w.Write(t.rotation.y); w.Write(t.rotation.z); w.Write(t.rotation.w);
                Xyz(w, t.lossyScale);
                Xyz(w, bounds.center);
                Xyz(w, bounds.size);
                Xyz(w, p0); Xyz(w, p1); Xyz(w, p2); Xyz(w, p3);

                var map = TerrainMeta.AlphaMap;
                Cell(w, map, p0); Cell(w, map, p1); Cell(w, map, p2); Cell(w, map, p3);
                w.Write(Writes(map, p0, p1, p2, p3));

                Records.Add(stream.ToArray());
            }
        }

        /// <summary>
        /// The rasterised cell count, taken by re-running the game's own ForEachParallel with a
        /// counting delegate. Runs in the prefix, so it reads no alpha state and writes none — the
        /// object's real Process is still to come.
        /// </summary>
        private static int Writes(TerrainAlphaMap map, Vector3 p0, Vector3 p1, Vector3 p2, Vector3 p3)
        {
            var count = 0;
            map.ForEachParallel(p0, p1, p2, p3, delegate { Interlocked.Increment(ref count); });
            return count;
        }

        /// <summary>Exactly ForEachParallel's own first four lines. `y` is never read.</summary>
        private static void Cell(BinaryWriter w, TerrainAlphaMap map, Vector3 v)
        {
            w.Write(map.Index(TerrainMeta.NormalizeX(v.x)));
            w.Write(map.Index(TerrainMeta.NormalizeZ(v.z)));
        }

        private static void Xyz(BinaryWriter w, Vector3 v)
        {
            w.Write(v.x); w.Write(v.y); w.Write(v.z);
        }

        /// <summary>
        /// ProcessProceduralObjects.Process runs twice — once at order 1 with an empty list, once for
        /// real — so a flush on the first would write an empty file and mark the dump done. The
        /// `_calls > 0` guard is the same one the height half needed and cost three captures to find.
        /// </summary>
        internal static void StageFinished(string stageName)
        {
            if (_enabled && stageName == "ProcessProceduralObjects" && _calls > 0) Flush();
        }

        internal static void Flush()
        {
            if (!_enabled || _flushed) return;
            _flushed = true;
            var total = 0;
            foreach (var r in Records) total += r.Length;
            var all = new byte[total];
            var at = 0;
            foreach (var r in Records) { Buffer.BlockCopy(r, 0, all, at, r.Length); at += r.Length; }
            Trace.WriteBytes("procobj-alpha.bin", all);
            Trace.Log("procobj-alpha: wrote " + Records.Count + " object(s) from " + _calls + " AddToAlphaMap calls");
        }
    }
}
