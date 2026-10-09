using System;
using System.IO;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Every `TerrainPath.CreateRoadCostmap` / `CreateRailCostmap` result as raw little-endian int32,
    /// x-major (`array[x, z]` at `x * res + z`, the port's layout), one file per call in call order:
    /// `costmap-NN-road.bin` / `costmap-NN-rail.bin`. MAPX_COSTMAP_TRACE=1 enables it. The A* layout
    /// stages break exact ties by heap order, so a single cell's cost moves a route; this is the
    /// oracle that names the cell.
    /// </summary>
    internal static class CostmapTrace
    {
        private static int _calls;

        internal static void Patch(Harmony harmony)
        {
            if (Environment.GetEnvironmentVariable("MAPX_COSTMAP_TRACE") != "1") return;
            var road = AccessTools.Method(typeof(TerrainPath), "CreateRoadCostmap");
            var rail = AccessTools.Method(typeof(TerrainPath), "CreateRailCostmap");
            if (road == null || rail == null)
            {
                Trace.Warn("costmap trace: TerrainPath.CreateRoadCostmap/CreateRailCostmap not found");
                return;
            }
            harmony.Patch(road, null, new HarmonyMethod(AccessTools.Method(typeof(CostmapTrace), nameof(RoadPostfix))));
            harmony.Patch(rail, null, new HarmonyMethod(AccessTools.Method(typeof(CostmapTrace), nameof(RailPostfix))));
            Trace.Log("costmap trace: enabled");
        }

        private static void RoadPostfix(int[,] __result) => Write(__result, "road");

        private static void RailPostfix(int[,] __result) => Write(__result, "rail");

        private static void Write(int[,] map, string kind)
        {
            if (map == null) return;
            int nx = map.GetLength(0), nz = map.GetLength(1);
            var bytes = new byte[nx * nz * 4];
            int o = 0;
            for (int x = 0; x < nx; x++)
            {
                for (int z = 0; z < nz; z++)
                {
                    int v = map[x, z];
                    bytes[o++] = (byte)v;
                    bytes[o++] = (byte)(v >> 8);
                    bytes[o++] = (byte)(v >> 16);
                    bytes[o++] = (byte)(v >> 24);
                }
            }
            string name = string.Format("costmap-{0:D2}-{1}.bin", _calls++, kind);
            Trace.WriteBytes(name, bytes);
            Trace.Log("costmap trace: wrote " + name + " (" + nx + "x" + nz + ")");
        }
    }
}
