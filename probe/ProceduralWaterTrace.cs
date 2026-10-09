using System;
using System.Collections.Generic;
using System.IO;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The oracle for ProcessProceduralObjects, AddToWaterMap half — ProceduralObjectTrace's sibling,
    /// writing its record layouts into procobj-water-{meshes,hits,origins,bary,transforms}.bin so the
    /// port's readers take them unchanged.
    ///
    /// Process, decompiled (worldgen/src/stages/proc_objects/water.rs carries the full body):
    ///
    /// <code>
    /// num2 = WaterMap.Index(NormalizeX(bounds.min.x));  num3 = WaterMap.Index(NormalizeZ(bounds.max.x));
    /// num4 = WaterMap.Index(NormalizeX(bounds.min.z));  num5 = WaterMap.Index(NormalizeZ(bounds.max.z));
    /// flag = component2 is BoxCollider &amp;&amp; transform.rotation == Quaternion.identity;
    /// origin = (DenormalizeX(normX), bounds.max.y + 1f, DenormalizeZ(normZ));
    /// if (!flag) Raycast(new Ray(origin, Vector3.down), out hitInfo, bounds.size.y + 1f + 1f);
    /// </code>
    ///
    /// The four loop bounds mix their axes, and are mirrored here LITERALLY: this file is ground truth,
    /// and a "corrected" bound would walk a rectangle the game never did.
    ///
    /// Differences from the height layouts, all in the values not the shapes:
    ///   origins: `top` is bounds.max.y + 1f and `height` is bounds.size.y + 1f + 1f — what was cast.
    ///   hits:    byte 2 marks a cell whose raycast `flag` skipped (box at identity rotation).
    ///
    /// MAPX_PROCOBJ_WATER (any value but 0) captures EVERY AddToWaterMap: ~110 objects and ~0.9M
    /// cells at size 4500, small enough that a sample would only lose the residual's objects.
    /// </summary>
    internal static class ProceduralWaterTrace
    {
        private static bool _enabled;
        private static int _calls;

        private static readonly List<byte[]> Meshes = new List<byte[]>();
        private static readonly List<byte[]> Hits = new List<byte[]>();
        private static readonly List<byte[]> Origins = new List<byte[]>();
        private static readonly List<byte[]> Barycentrics = new List<byte[]>();
        private static readonly List<byte[]> Transforms = new List<byte[]>();

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_PROCOBJ_WATER");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;
            // Driven from StagePatches' ProceduralObject prefix, as ProceduralObjectTrace is — see the
            // note there on why a second patch of its own never fired.
            _enabled = true;
            Trace.Log("procobj water: enabled (every AddToWaterMap)");
        }

        /// Runs BEFORE the game's Process, so the maps are the ones it is about to read.
        internal static void Observe(object instance)
        {
            if (!_enabled) return;
            var target = instance as AddToWaterMap;
            if (target == null) return;
            var index = _calls++;
            try
            {
                var collider = target.GetComponent<Collider>();
                if (collider == null) return;
                Meshes.Add(ProceduralObjectTrace.MeshRecord(index, target.gameObject, collider));
                Transforms.Add(ProceduralObjectTrace.TransformRecord(index, target.gameObject));
                WriteHits(index, target, collider);
            }
            catch (Exception e) { Trace.Warn("procobj water " + index + ": " + e.Message); }
        }

        /// <summary>
        /// Same layouts as ProceduralObjectTrace.WriteHits: origins (index, x0 x1 z0 z1, top, height,
        /// x origins, z origins), hits (index, bounds, per cell byte + point.y), bary (index, bounds,
        /// per cell triangle, barycentric, normal, point). Cells z outer, x inner, as Process walks.
        /// </summary>
        private static void WriteHits(int index, AddToWaterMap target, Collider collider)
        {
            var map = TerrainMeta.WaterMap;
            var bounds = collider.bounds;
            var x0 = map.Index(TerrainMeta.NormalizeX(bounds.min.x));
            var x1 = map.Index(TerrainMeta.NormalizeZ(bounds.max.x));
            var z0 = map.Index(TerrainMeta.NormalizeX(bounds.min.z));
            var z1 = map.Index(TerrainMeta.NormalizeZ(bounds.max.z));
            var skip = collider is BoxCollider && target.transform.rotation == Quaternion.identity;
            float top = bounds.max.y + 1f;
            float distance = bounds.size.y + 1f + 1f;

            using (var ostream = new MemoryStream())
            using (var ow = new BinaryWriter(ostream))
            {
                ow.Write(index);
                ow.Write(x0); ow.Write(x1); ow.Write(z0); ow.Write(z1);
                ow.Write(top);
                ow.Write(distance);
                for (var j = x0; j <= x1; j++) ow.Write(TerrainMeta.DenormalizeX(map.Coordinate(j)));
                for (var i = z0; i <= z1; i++) ow.Write(TerrainMeta.DenormalizeZ(map.Coordinate(i)));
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
                        var origin = new Vector3(TerrainMeta.DenormalizeX(normX), bounds.max.y + 1f,
                                                 TerrainMeta.DenormalizeZ(normZ));
                        RaycastHit info = default;
                        var hit = !skip && collider.Raycast(new Ray(origin, Vector3.down), out info,
                                                            bounds.size.y + 1f + 1f);
                        w.Write(skip ? (byte)2 : hit ? (byte)1 : (byte)0);
                        w.Write(hit ? info.point.y : 0f);
                        bw.Write(hit ? info.triangleIndex : -1);
                        var bary = hit ? info.barycentricCoordinate : Vector3.zero;
                        bw.Write(bary.x); bw.Write(bary.y); bw.Write(bary.z);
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

        /// The same `_calls > 0` guard as ProceduralObjectTrace.StageFinished: Process runs once at
        /// order 1 with nothing registered.
        internal static void StageFinished(string stageName)
        {
            if (_enabled && stageName == "ProcessProceduralObjects" && _calls > 0) Flush();
        }

        private static bool _flushed;

        internal static void Flush()
        {
            if (!_enabled || _flushed) return;
            _flushed = true;
            Trace.WriteBytes("procobj-water-meshes.bin", ProceduralObjectTrace.Concat(Meshes));
            Trace.WriteBytes("procobj-water-hits.bin", ProceduralObjectTrace.Concat(Hits));
            Trace.WriteBytes("procobj-water-origins.bin", ProceduralObjectTrace.Concat(Origins));
            Trace.WriteBytes("procobj-water-bary.bin", ProceduralObjectTrace.Concat(Barycentrics));
            Trace.WriteBytes("procobj-water-transforms.bin", ProceduralObjectTrace.Concat(Transforms));
            Trace.Log("procobj water: wrote " + Meshes.Count + " meshes, " + Hits.Count
                      + " hit blocks from " + _calls + " AddToWaterMap.Process calls");
        }
    }
}
