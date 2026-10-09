using System;
using System.IO;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Exact (worldPos -&gt; height) pairs from TerrainHeightMap.GetHeight, the counterpart to
    /// NormalTrace. GetNormal reached bit-exactness only once its inputs could be measured one
    /// step at a time; GetHeight is now the last unmeasured sampler on the river walk, and the
    /// path dump cannot stand in for it — its nodes are post-Smoothen/Resample, and the walk sinks
    /// y toward the terrain rather than assigning GetHeight, so neither carries a raw sample.
    ///
    /// MAPX_HEIGHT_TRACE=&lt;count&gt; records up to that many pairs while the named stage runs
    /// (MAPX_HEIGHT_STAGE, default GenerateRiverLayout) and writes heights.bin: four float32 per
    /// record, position then height.
    /// </summary>
    internal static class HeightTrace
    {
        private static int _limit;
        private static string _stage;
        private static bool _active;
        private static int _count;
        private static MemoryStream _buffer;
        private static BinaryWriter _writer;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_HEIGHT_TRACE");
            if (string.IsNullOrEmpty(spec) || !int.TryParse(spec.Trim(), out _limit) || _limit <= 0)
                return;

            _stage = Environment.GetEnvironmentVariable("MAPX_HEIGHT_STAGE");
            if (string.IsNullOrEmpty(_stage)) _stage = "GenerateRiverLayout";

            var target = AccessTools.Method(typeof(TerrainHeightMap), "GetHeight", new[] { typeof(Vector3) });
            if (target == null)
            {
                Trace.Warn("height trace: TerrainHeightMap.GetHeight(Vector3) not found");
                return;
            }

            _buffer = new MemoryStream(_limit * 16);
            _writer = new BinaryWriter(_buffer);
            harmony.Patch(target, null, new HarmonyMethod(AccessTools.Method(typeof(HeightTrace), nameof(Postfix))));
            Trace.Log("height trace: up to " + _limit + " pairs during " + _stage);
        }

        internal static void StageStarted(string stage)
        {
            if (_writer != null && stage == _stage) _active = true;
        }

        internal static void StageFinished(string stage)
        {
            if (_writer == null || stage != _stage) return;
            _active = false;
            Trace.WriteBytes("heights.bin", _buffer.ToArray());
            Trace.Log("height trace: wrote " + _count + " pairs");
        }

        private static void Postfix(Vector3 worldPos, float __result)
        {
            if (!_active || _count >= _limit) return;
            _count++;
            _writer.Write(worldPos.x);
            _writer.Write(worldPos.y);
            _writer.Write(worldPos.z);
            _writer.Write(__result);
        }
    }
}
