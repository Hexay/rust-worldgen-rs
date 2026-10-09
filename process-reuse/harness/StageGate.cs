using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Threading;
using HarmonyLib;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Skips pipeline stages so a seed search stops paying for output it never reads. At size 4500 the
    /// cliff/decor block is 44% of generation and the mesh tail another 4%, and nothing in either can
    /// change a monument, road, rail, cave or biome — see ../README.md for the cost table and the
    /// soundness argument.
    ///
    /// MAPX_STAGES holds the set to KEEP: comma-separated indices and ranges, e.g. "0-50" or
    /// "0-50,71-78". Unset means every stage runs. An index is execution order and matches the #
    /// column of ../../STAGE-GRAPH.md.
    ///
    /// Gating happens in ShouldRun, the pipeline's own gate, rather than by suppressing Process — a
    /// skipped stage is then indistinguishable from one the game itself declined to run, and the
    /// stage log records the same thing either way.
    /// </summary>
    internal static class StageGate
    {
        private static HashSet<int> _keep;
        private static string _spec;
        private static int _index = -1;
        private static readonly List<string> Skipped = new List<string>();
        private static readonly object Gate = new object();

        internal static bool Armed => _keep != null;

        internal static void Init()
        {
            _spec = Environment.GetEnvironmentVariable("MAPX_STAGES");
            if (string.IsNullOrEmpty(_spec)) return;

            _keep = Parse(_spec);
            if (_keep == null)
            {
                Log.Warn("MAPX_STAGES unparseable, running every stage: " + _spec);
                return;
            }

            Log.Info($"stage gate armed — keeping {_keep.Count} stages: {_spec}");
        }

        private static HashSet<int> Parse(string spec)
        {
            var keep = new HashSet<int>();
            foreach (var part in spec.Split(new[] { ',' }, StringSplitOptions.RemoveEmptyEntries))
            {
                var range = part.Trim().Split('-');
                if (range.Length == 1 && int.TryParse(range[0], out var one))
                {
                    keep.Add(one);
                    continue;
                }
                if (range.Length == 2 && int.TryParse(range[0], out var lo) && int.TryParse(range[1], out var hi) && hi >= lo)
                {
                    for (var i = lo; i <= hi; i++) keep.Add(i);
                    continue;
                }
                return null;
            }
            return keep.Count > 0 ? keep : null;
        }

        internal static void Patch(Harmony harmony)
        {
            if (!Armed) return;

            // ShouldRun is virtual, not abstract, so the base declaration is itself a real target and
            // the overrides are extra. IsAssignableFrom(self) is true, so the base is in this set.
            var baseType = typeof(ProceduralComponent);
            var targets = baseType.Assembly.GetTypes()
                .Where(t => baseType.IsAssignableFrom(t))
                .Select(t => t.GetMethod("ShouldRun",
                    BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly))
                .Where(m => m != null && !m.IsAbstract)
                .ToList();

            var prefix = new HarmonyMethod(typeof(StageGate).GetMethod(
                nameof(GatePrefix), BindingFlags.Static | BindingFlags.NonPublic));

            var patched = 0;
            foreach (var target in targets)
            {
                try { harmony.Patch(target, prefix); patched++; }
                catch (Exception ex) { Log.Warn("cannot gate " + target.DeclaringType?.Name + " — " + ex.Message); }
            }

            if (patched == 0)
            {
                Log.Result("ABORT — stage gate patched nothing; every stage would run unskipped");
                _keep = null;
                return;
            }

            Log.Info($"stage gate patched {patched} of {targets.Count} ShouldRun declarations");
        }

        /// <summary>
        /// The index is the count of ShouldRun calls so far, which is execution order because the
        /// pipeline asks exactly once per stage before running it. Verified against the recorded
        /// traces, where every stage contributes one shouldRun record at order 2*#.
        /// </summary>
        private static bool GatePrefix(object __instance, ref bool __result)
        {
            var index = Interlocked.Increment(ref _index);
            if (_keep.Contains(index)) return true;

            __result = false;
            lock (Gate) Skipped.Add(index + ":" + __instance?.GetType().Name);
            return false;
        }

        internal static void Begin()
        {
            if (!Armed) return;
            Interlocked.Exchange(ref _index, -1);
            lock (Gate) Skipped.Clear();
        }

        internal static void Report()
        {
            if (!Armed) return;

            lock (Gate)
            {
                var seen = _index + 1;
                Log.Result($"GATE spec={_spec} asked={seen} kept={seen - Skipped.Count} skipped={Skipped.Count}");
                Log.Info("  skipped: " + string.Join(" ", Skipped));
            }
        }
    }
}
