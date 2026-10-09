using System;
using System.IO;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Exact (worldPos -&gt; normal) pairs from TerrainHeightMap.GetNormal, for the same reason
    /// ErosionTrace dumps angle maps: the function bottoms out in Vector3.Slerp, which is an
    /// InternalCall into the native player and therefore cannot be decompiled. A port has to
    /// measure it, and a walk that steers by the normal amplifies a one-ulp error over 600 steps.
    ///
    /// MAPX_NORMAL_TRACE=&lt;count&gt; records up to that many pairs while the named stage runs
    /// (MAPX_NORMAL_STAGE, default GenerateRiverLayout) and writes normals.bin: six float32 per
    /// record, position then normal.
    /// </summary>
    internal static class NormalTrace
    {
        private static int _limit;
        private static string _stage;
        private static bool _active;
        private static int _count;
        private static MemoryStream _buffer;
        private static BinaryWriter _writer;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_NORMAL_TRACE");
            if (string.IsNullOrEmpty(spec) || !int.TryParse(spec.Trim(), out _limit) || _limit <= 0)
                return;

            _stage = Environment.GetEnvironmentVariable("MAPX_NORMAL_STAGE");
            if (string.IsNullOrEmpty(_stage)) _stage = "GenerateRiverLayout";

            var target = AccessTools.Method(typeof(TerrainHeightMap), "GetNormal", new[] { typeof(Vector3) });
            if (target == null)
            {
                Trace.Warn("normal trace: TerrainHeightMap.GetNormal(Vector3) not found");
                return;
            }

            _buffer = new MemoryStream(_limit * 24);
            _writer = new BinaryWriter(_buffer);
            harmony.Patch(target, null, new HarmonyMethod(AccessTools.Method(typeof(NormalTrace), nameof(Postfix))));
            Trace.Log("normal trace: up to " + _limit + " pairs during " + _stage);
        }

        internal static void StageStarted(string stage)
        {
            if (_writer != null && stage == _stage) _active = true;
        }

        internal static void StageFinished(string stage)
        {
            if (_writer == null || stage != _stage) return;
            _active = false;
            Trace.WriteBytes("normals.bin", _buffer.ToArray());
            Trace.Log("normal trace: wrote " + _count + " pairs");
        }

        private static void Postfix(Vector3 worldPos, Vector3 __result)
        {
            if (!_active || _count >= _limit) return;
            _count++;
            Xyz(worldPos);
            Xyz(__result);
        }

        private static void Xyz(Vector3 v)
        {
            _writer.Write(v.x);
            _writer.Write(v.y);
            _writer.Write(v.z);
        }
    }
}
