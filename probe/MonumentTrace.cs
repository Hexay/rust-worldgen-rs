using System;
using System.IO;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The RNG draw stream consumed by a PlaceMonuments instance.
    ///
    /// PlaceMonuments' candidate loop is inline in Process, so there is no method to hook per
    /// attempt. But every attempt draws exactly three values — Range for x, Range for z, Value for
    /// the filter roll — so the SeedRandom stream *is* the attempt stream, and its length says how
    /// many attempts each prefab took before the loop broke. That makes it the step-granularity
    /// oracle the river walk got from heights.bin, without a bespoke hook.
    ///
    /// MAPX_MONUMENT_TRACE=&lt;count&gt; records up to that many draws per stage whose ResourceFolder
    /// is listed in MAPX_MONUMENT_FOLDER, and writes monument-draws-&lt;order&gt;.bin: three uint32
    /// per record — seed before, seed after, and the result's raw bits. The count is per stage, and
    /// the buffer resets between them, so one run covers every pre-placement-map instance.
    /// </summary>
    internal static class MonumentTrace
    {
        private static int _limit;
        private static StageScope _scope;
        private static int _count;
        private static MemoryStream _buffer;
        private static BinaryWriter _writer;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_MONUMENT_TRACE");
            if (string.IsNullOrEmpty(spec) || !int.TryParse(spec.Trim(), out _limit) || _limit <= 0)
                return;

            _scope = new StageScope(Environment.GetEnvironmentVariable("MAPX_MONUMENT_FOLDER"),
                "monument/military_bases");

            var byRef = typeof(uint).MakeByRefType();
            var rangeFloat = AccessTools.Method(typeof(SeedRandom), "Range",
                new[] { byRef, typeof(float), typeof(float) });
            var value = AccessTools.Method(typeof(SeedRandom), "Value", new[] { byRef });
            if (rangeFloat == null || value == null)
            {
                Trace.Warn("monument trace: SeedRandom.Range/Value(ref uint) not found");
                return;
            }

            _buffer = new MemoryStream(_limit * 12);
            _writer = new BinaryWriter(_buffer);
            harmony.Patch(rangeFloat, new HarmonyMethod(AccessTools.Method(typeof(MonumentTrace), nameof(PrefixSeed))),
                new HarmonyMethod(AccessTools.Method(typeof(MonumentTrace), nameof(PostfixFloat))));
            harmony.Patch(value, new HarmonyMethod(AccessTools.Method(typeof(MonumentTrace), nameof(PrefixSeed))),
                new HarmonyMethod(AccessTools.Method(typeof(MonumentTrace), nameof(PostfixFloat))));
            Trace.Log("monument trace: up to " + _limit + " draws per stage during " + _scope.Describe());
        }

        internal static void StageStarted(string stage, object component, int order)
        {
            if (_writer == null || !_scope.Enter(stage, component, order)) return;
            _buffer.SetLength(0);
            _count = 0;
        }

        internal static void StageFinished(string stage)
        {
            if (_writer == null || !_scope.Leave(stage, out var order)) return;
            Trace.WriteBytes(StageScope.FileName("monument-draws", order), _buffer.ToArray());
            Trace.Log("monument trace: wrote " + _count + " draws for order " + order);
        }

        // The seed is mutated in place, so the pre-call state has to be captured in a Prefix; a
        // Postfix alone would only ever see the value it already advanced to.
        private static void PrefixSeed(ref uint seed, out uint __state) => __state = seed;

        private static void PostfixFloat(ref uint seed, float __result, uint __state)
        {
            if (!_scope.Active || _count >= _limit) return;
            _count++;
            _writer.Write(__state);
            _writer.Write(seed);
            _writer.Write(BitConverter.ToUInt32(BitConverter.GetBytes(__result), 0));
        }
    }
}
