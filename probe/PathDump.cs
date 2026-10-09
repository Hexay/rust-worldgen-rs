using System;
using System.Collections.Generic;
using System.IO;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Per-stage path lists — ground truth for the layout stages, the way Snapshots is for layers.
    ///
    /// traces/*/paths.json holds the FINAL set, which cannot say which stage produced a path or
    /// what it looked like before a later stage resampled it. Nodes go to a sidecar .bin as raw
    /// float32 rather than through JSON so a diff is bit-exact rather than round-trip-exact.
    /// </summary>
    internal static class PathDump
    {
        internal static void Write(string dir)
        {
            var path = TerrainMeta.Path;
            if (path == null) return;

            var manifest = new List<object>();
            using (var nodes = new MemoryStream())
            using (var writer = new BinaryWriter(nodes))
            {
                Append(manifest, writer, "River", Lists(path, "Rivers"));
                Append(manifest, writer, "Road", Lists(path, "Roads"));
                Append(manifest, writer, "Rail", Lists(path, "Rails"));
                Append(manifest, writer, "Powerline", Lists(path, "Powerlines"));

                if (manifest.Count == 0) return;
                Trace.WriteBytes(dir + "paths.bin", nodes.ToArray());
            }

            Trace.WriteJson(dir + "paths.json", manifest);
        }

        /// <summary>
        /// Each path contributes Points then Tangents to the blob. Tangents are included because
        /// RecalculateTangents is its own step a port can get wrong independently of the nodes.
        /// </summary>
        private static void Append(List<object> manifest, BinaryWriter writer, string kind, List<PathList> list)
        {
            if (list == null) return;

            foreach (var item in list)
            {
                var interpolator = item?.Path;
                if (interpolator?.Points == null) continue;

                manifest.Add(new Dictionary<string, object>
                {
                    { "kind", kind },
                    { "name", item.Name },
                    { "offset", writer.BaseStream.Position },
                    { "count", interpolator.Points.Length },
                    { "hasTangents", interpolator.Tangents != null },
                    { "circular", interpolator.Circular },
                    { "length", interpolator.Length },
                    { "spline", item.Spline },
                    { "start", item.Start },
                    { "end", item.End },
                    { "width", item.Width },
                    { "innerPadding", item.InnerPadding },
                    { "outerPadding", item.OuterPadding },
                    { "innerFade", item.InnerFade },
                    { "outerFade", item.OuterFade },
                    { "randomScale", item.RandomScale },
                    { "meshOffset", item.MeshOffset },
                    { "terrainOffset", item.TerrainOffset },
                    { "splat", item.Splat },
                    { "topology", item.Topology },
                    { "procgenNodes", ProcgenNodes(item) },
                });

                foreach (var point in interpolator.Points) Xyz(writer, point);

                if (interpolator.Tangents == null) continue;
                foreach (var tangent in interpolator.Tangents) Xyz(writer, tangent);
            }
        }

        /// <summary>
        /// PathList.ProcgenStartNode as [x, y] costmap cells, null when the list has none.
        ///
        /// The A* chain the ring stages leave behind, and the target set GenerateRailLayout and
        /// GenerateRoadLayout seed from. It cannot be recovered from Points: those have been through
        /// Smoothen and Resample, neither of which is invertible back to integer cells.
        /// </summary>
        private static List<int[]> ProcgenNodes(PathList list)
        {
            if (list.ProcgenStartNode == null) return null;

            var nodes = new List<int[]>();
            for (var node = list.ProcgenStartNode; node != null; node = node.next)
                nodes.Add(new[] { node.point.x, node.point.y });
            return nodes;
        }

        // TerrainPath's per-kind lists are internal to Assembly-CSharp.
        private static List<PathList> Lists(TerrainPath path, string field) =>
            typeof(TerrainPath)
                .GetField(field, System.Reflection.BindingFlags.Instance | System.Reflection.BindingFlags.NonPublic)
                ?.GetValue(path) as List<PathList>;

        private static void Xyz(BinaryWriter writer, Vector3 v)
        {
            writer.Write(v.x);
            writer.Write(v.y);
            writer.Write(v.z);
        }
    }
}
