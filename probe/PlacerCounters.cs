using System;
using System.Collections.Generic;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The reject/accept funnel inside a placer stage, per stage order.
    ///
    /// `stages.jsonl` gives one `ms` per stage and nothing inside it, which is why 96 s of
    /// PlaceCliffsUniform has two incompatible explanations that its per-site average cannot
    /// separate (docs/perf/PERF-PLACERS.md): either the reject path is expensive and 12 M of them are the
    /// cost, or a small accepted fraction runs 112 orientations each and that is. The two lead to
    /// different ports.
    ///
    /// Counting the *checks* rather than the loop settles it without a transpiler. The five
    /// `Prefab.Apply*` methods are short-circuited in a fixed order, so their call counts are the
    /// funnel:
    ///
    ///   getFactor          ~ pivot-filter evaluations ~ sites visited
    ///   applyTerrainFilters  orientations reached at all, i.e. sites that passed the pivot filter
    ///   applyTerrainAnchors  … that passed the filters, and so on down
    ///
    /// A ratio, not a timing. Harmony postfixes on methods called tens of millions of times inflate
    /// the stage's own `ms`, so a counted run's timings are not comparable with an uncounted one —
    /// which is why this is its own env var and off by default.
    ///
    /// MAPX_PLACER_COUNTERS=1 enables it; output is placer-counters.json.
    /// </summary>
    internal static class PlacerCounters
    {
        /// In short-circuit order, so the output reads top to bottom as the funnel.
        private static readonly string[] Names =
        {
            "getFactor", "applyDecorComponents", "applyTerrainFilters", "applyTerrainAnchors",
            "applyTerrainChecks", "applyWaterChecks", "applyEnvironmentVolumeChecks", "addPrefab",
            "getDistanceInfo",
        };

        private const int GetFactor = 0;
        private const int DecorComponents = 1;
        private const int TerrainFilters = 2;
        private const int TerrainAnchors = 3;
        private const int TerrainChecks = 4;
        private const int WaterChecks = 5;
        private const int EnvironmentVolumes = 6;
        private const int AddPrefab = 7;
        private const int GetDistanceInfo = 8;

        /// Per counter. Not per stage *and* counter: the counters are bumped from the hot path and
        /// a dictionary lookup there would be most of the cost. The current stage is snapshotted
        /// and subtracted at the stage boundary instead.
        private static readonly long[] _counts = new long[9];
        private static long[] _stageStart;
        private static int _stageOrder = -1;
        private static string _stageType;
        private static string _stageFolder;
        private static readonly List<object> _stages = new List<object>();
        private static bool _enabled;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_PLACER_COUNTERS");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;

            var patched = 0;
            foreach (var target in new (Type, string, string)[]
            {
                (typeof(SpawnFilter), "GetFactor", nameof(CountGetFactor)),
                (typeof(Prefab), "ApplyDecorComponents", nameof(CountDecorComponents)),
                (typeof(Prefab), "ApplyTerrainFilters", nameof(CountTerrainFilters)),
                (typeof(Prefab), "ApplyTerrainAnchors", nameof(CountTerrainAnchors)),
                (typeof(Prefab), "ApplyTerrainChecks", nameof(CountTerrainChecks)),
                (typeof(Prefab), "ApplyWaterChecks", nameof(CountWaterChecks)),
                (typeof(Prefab), "ApplyEnvironmentVolumeChecks", nameof(CountEnvironmentVolumes)),
            })
            {
                // Every overload: ApplyTerrainAnchors has two and SpawnFilter.GetFactor has two, and
                // which one a placer calls is not something to assume.
                foreach (var method in target.Item1.GetMethods())
                {
                    if (method.Name != target.Item2 || method.IsStatic) continue;
                    try
                    {
                        harmony.Patch(method, null,
                            new HarmonyMethod(AccessTools.Method(typeof(PlacerCounters), target.Item3)));
                        patched++;
                    }
                    catch (Exception ex) { Trace.Warn("placer counters: " + target.Item2 + " — " + ex.Message); }
                }
            }

            // PlaceMonuments.GetDistanceInfo — private, so AccessTools rather than the public-only
            // GetMethods loop above.
            //
            // This is the denominator MonumentScoreTrace lacks. Between the filter roll's `continue`
            // and the score-gate injection point TryFindSpawn has exactly ONE other `continue`, the
            // distance reject, and nothing between the roll and GetDistanceInfo can skip at all. So
            // every candidate that passes the roll reaches here, and `getDistanceInfo - <score
            // records>` is precisely the distance rejects — no transpiler, no second capture.
            var distance = AccessTools.Method(typeof(PlaceMonuments), "GetDistanceInfo");
            if (distance == null)
            {
                Trace.Warn("placer counters: PlaceMonuments.GetDistanceInfo not found — the distance "
                    + "reject stays unattributed");
            }
            else
            {
                try
                {
                    harmony.Patch(distance, null,
                        new HarmonyMethod(AccessTools.Method(typeof(PlacerCounters), nameof(CountGetDistanceInfo))));
                    patched++;
                }
                catch (Exception ex) { Trace.Warn("placer counters: GetDistanceInfo — " + ex.Message); }
            }

            foreach (var method in typeof(World).GetMethods())
            {
                if (method.Name != "AddPrefab") continue;
                try
                {
                    harmony.Patch(method, null,
                        new HarmonyMethod(AccessTools.Method(typeof(PlacerCounters), nameof(CountAddPrefab))));
                    patched++;
                }
                catch (Exception ex) { Trace.Warn("placer counters: AddPrefab — " + ex.Message); }
            }

            if (patched == 0) return;
            _enabled = true;
            Trace.Log("placer counters: enabled (" + patched + " methods) — stage ms is inflated on this run");
        }

        internal static void StageStarted(string stage, object component, int order)
        {
            if (!_enabled) return;
            _stageStart = (long[])_counts.Clone();
            _stageOrder = order;
            _stageType = stage;
            _stageFolder = AccessTools.Field(component?.GetType(), "ResourceFolder")?.GetValue(component) as string;
        }

        internal static void StageFinished(string stage)
        {
            if (!_enabled || _stageOrder < 0 || _stageStart == null) return;

            var record = new Dictionary<string, object>
            {
                { "order", _stageOrder },
                { "type", _stageType },
                { "folder", _stageFolder },
            };
            var any = false;
            for (var i = 0; i < Names.Length; i++)
            {
                var delta = _counts[i] - _stageStart[i];
                record[Names[i]] = delta;
                if (delta > 0) any = true;
            }
            _stageOrder = -1;
            // Every stage in the pipeline passes through here; only the ones that actually ran a
            // check are worth a row, or the file is 90 rows of zeroes.
            if (!any) return;

            _stages.Add(record);
            Trace.WriteJson("placer-counters.json", _stages);
        }

        // One method per counter rather than a shared one taking an index: a Harmony postfix cannot
        // be given a constant argument, and reading the index out of __originalMethod on every call
        // would cost more than the increment.
        private static void CountGetFactor() => _counts[GetFactor]++;
        private static void CountDecorComponents() => _counts[DecorComponents]++;
        private static void CountTerrainFilters() => _counts[TerrainFilters]++;
        private static void CountTerrainAnchors() => _counts[TerrainAnchors]++;
        private static void CountTerrainChecks() => _counts[TerrainChecks]++;
        private static void CountWaterChecks() => _counts[WaterChecks]++;
        private static void CountEnvironmentVolumes() => _counts[EnvironmentVolumes]++;
        private static void CountAddPrefab() => _counts[AddPrefab]++;
        private static void CountGetDistanceInfo() => _counts[GetDistanceInfo]++;
    }
}
