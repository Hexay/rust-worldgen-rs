using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using System.Threading;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The reject/accept funnel inside a placer stage, per stage order.
    ///
    /// `stages.jsonl` gives one `ms` per stage and nothing inside it, which is why 96 s of
    /// PlaceCliffsUniform has two incompatible explanations that its per-site average cannot
    /// separate (docs/perf/PERF-PLACERS.md). Counting the *checks* rather than the loop settles it
    /// without a transpiler: the gates are short-circuited in a fixed order, so their call counts
    /// are the funnel. A ratio, not a timing — these postfixes inflate the stage's own `ms`.
    ///
    /// MAPX_PLACER_COUNTERS=1 enables it; output is placer-counters.json. A key is written only
    /// when its hook bound, so an absent key means "not observable on this build", never 0.
    ///
    /// <b>27148878 semantics</b> (research/2026-12-08-port-27148878/cliffs-decor.md, monuments-dungeon.md):
    /// - Every counter is Interlocked: PlaceCliffsUniform calls SpawnFilter.GetFactor and the
    ///   filter/anchor/check gates from Parallel.For, where `++` loses increments.
    /// - PlaceCliffsUniform no longer goes through Prefab.Apply{Decor,Filters,Anchors,Checks}; it
    ///   calls the Transform extensions directly. During that stage those four counters come from
    ///   the extensions instead, and count what the new code evaluates: decor once per prefab per
    ///   site that passed the pivot filter, then filters/anchors/checks for EVERY prefab x
    ///   deduplicated orientation (no break at the first spawned prefab, fewer than the old 112
    ///   orientations). Water/env-volume checks run lazily, only for a would-be winner. Not
    ///   comparable with 25675327 counts. `cliffCandidates` (batched candidates),
    ///   `pivotFilterCalls` (includes dirty-cell re-evaluations) and `cliffSitesPassed`
    ///   (TryPlaceCandidate calls) make the new funnel readable; getFactor includes re-evaluations.
    /// - PlaceDecorUniform has a pre-gate, `canPassTerrainFilters`, between the pivot roll and
    ///   ApplyDecorComponents.
    /// - PlaceMonuments: GetDistanceInfo is gone. `checkTierPlacement` (every roll survivor, now
    ///   the first gate), `tryGetDistanceScore`, and `heightBlendOverlapsTopology` (a new reject
    ///   gate after the dungeon snap, also in Roadside) replace the old `getDistanceInfo`.
    /// </summary>
    internal static class PlacerCounters
    {
        private static readonly List<string> Names = new List<string>();
        private static readonly List<int> Bound = new List<int>();
        private static long[] _counts = new long[0];
        private static long[] _stageStart;
        private static int _stageOrder = -1;
        private static string _stageType;
        private static string _stageFolder;
        private static readonly List<object> _stages = new List<object>();
        private static bool _enabled;
        private static volatile bool _cliffsUniform;
        private static FieldInfo _cliffBatch;

        // Indices in short-circuit order; Names is filled in the same order.
        private const int GetFactor = 0, CanPass = 1, Decor = 2, Filters = 3, Anchors = 4, Checks = 5, Water = 6,
            Volumes = 7, AddPrefab = 8, Tier = 9, DistanceScore = 10, HeightBlend = 11, CliffCandidates = 12,
            PivotCalls = 13, CliffSites = 14;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_PLACER_COUNTERS");
            if (string.IsNullOrEmpty(spec) || spec.Trim() == "0") return;

            Names.AddRange(new[]
            {
                "getFactor", "canPassTerrainFilters", "applyDecorComponents", "applyTerrainFilters",
                "applyTerrainAnchors", "applyTerrainChecks", "applyWaterChecks", "applyEnvironmentVolumeChecks",
                "addPrefab", "checkTierPlacement", "tryGetDistanceScore", "heightBlendOverlapsTopology",
                "cliffCandidates", "pivotFilterCalls", "cliffSitesPassed",
            });
            _counts = new long[Names.Count];

            // Every public instance overload: ApplyTerrainAnchors and GetFactor have two each.
            Hook(harmony, GetFactor, Public(typeof(SpawnFilter), "GetFactor"), nameof(CountGetFactor));
            Hook(harmony, CanPass, Public(typeof(Prefab), "CanPassTerrainFilters"), nameof(CountCanPass));
            Hook(harmony, Decor, Public(typeof(Prefab), "ApplyDecorComponents"), nameof(CountPrefabDecor));
            Hook(harmony, Filters, Public(typeof(Prefab), "ApplyTerrainFilters"), nameof(CountPrefabFilters));
            Hook(harmony, Anchors, Public(typeof(Prefab), "ApplyTerrainAnchors"), nameof(CountPrefabAnchors));
            Hook(harmony, Checks, Public(typeof(Prefab), "ApplyTerrainChecks"), nameof(CountPrefabChecks));
            Hook(harmony, Water, Public(typeof(Prefab), "ApplyWaterChecks"), nameof(CountWater));
            Hook(harmony, Volumes, Public(typeof(Prefab), "ApplyEnvironmentVolumeChecks"), nameof(CountVolumes));
            Hook(harmony, AddPrefab, Public(typeof(World), "AddPrefab", true), nameof(CountAddPrefab));
            Hook(harmony, Tier, Public(typeof(MonumentInfo), "CheckTierPlacement"), nameof(CountTier));
            Hook(harmony, DistanceScore, One(typeof(PlaceMonuments), "TryGetDistanceScore"), nameof(CountDistanceScore));
            Hook(harmony, HeightBlend, Public(typeof(Prefab), "HeightBlendOverlapsTopology"), nameof(CountHeightBlend));

            // PlaceCliffsUniform's direct extension calls. Each Prefab.Apply* is a one-line forward to
            // exactly one of these, so counting them only inside that stage cannot double count.
            Hook(harmony, Decor, Ext(typeof(DecorComponentEx), "ApplyDecorComponents", 5), nameof(CountExtDecor));
            Hook(harmony, Filters, Ext(typeof(TerrainFilterEx), "ApplyTerrainFilters", 6), nameof(CountExtFilters));
            Hook(harmony, Anchors, Ext(typeof(TerrainAnchorEx), "ApplyTerrainAnchors", 7), nameof(CountExtAnchors));
            Hook(harmony, Checks, Ext(typeof(TerrainCheckEx), "ApplyTerrainChecks", 6), nameof(CountExtChecks));

            _cliffBatch = AccessTools.Field(typeof(PlaceCliffsUniform), "batch");
            if (_cliffBatch == null) Trace.Warn("placer counters: PlaceCliffsUniform.batch not found — no cliffCandidates");
            else Hook(harmony, CliffCandidates, One(typeof(PlaceCliffsUniform), "ProcessBatch"), nameof(CountCliffBatch), prefix: true);
            Hook(harmony, PivotCalls, One(typeof(PlaceCliffsUniform), "PassesPivotFilter"), nameof(CountPivotCall));
            Hook(harmony, CliffSites, One(typeof(PlaceCliffsUniform), "TryPlaceCandidate"), nameof(CountCliffSite));

            if (Bound.Count == 0) return;
            _enabled = true;
            Trace.Log("placer counters: enabled (" + Bound.Count + " of " + Names.Count + " counters bound) — stage ms is inflated on this run");
        }

        private static IEnumerable<MethodInfo> Public(Type type, string name, bool statics = false)
        {
            foreach (var method in type.GetMethods())
                if (method.Name == name && method.IsStatic == statics) yield return method;
        }

        private static IEnumerable<MethodInfo> One(Type type, string name)
        {
            var method = AccessTools.Method(type, name);
            if (method != null) yield return method;
        }

        /// <summary>The bool/void-returning extension overload taking `parameters` arguments.</summary>
        private static IEnumerable<MethodInfo> Ext(Type type, string name, int parameters)
        {
            foreach (var method in type.GetMethods())
                if (method.Name == name && method.IsStatic && method.GetParameters().Length == parameters) yield return method;
        }

        /// <summary>Loud on zero overloads: a counter whose hook did not bind is dropped from the output.</summary>
        private static void Hook(Harmony harmony, int counter, IEnumerable<MethodInfo> targets, string counterMethod, bool prefix = false)
        {
            var patch = new HarmonyMethod(AccessTools.Method(typeof(PlacerCounters), counterMethod));
            var patched = 0;
            foreach (var method in targets)
            {
                try
                {
                    harmony.Patch(method, prefix ? patch : null, prefix ? null : patch);
                    patched++;
                }
                catch (Exception ex) { Trace.Warn("placer counters: " + method.DeclaringType?.Name + "." + method.Name + " — " + ex.Message); }
            }
            if (patched == 0) Trace.Warn("placer counters: no method bound for '" + Names[counter] + "' (" + counterMethod + ") — the key is omitted");
            else if (!Bound.Contains(counter)) Bound.Add(counter);
        }

        internal static void StageStarted(string stage, object component, int order)
        {
            if (!_enabled) return;
            _stageStart = Snapshot();
            _stageOrder = order;
            _stageType = stage;
            _cliffsUniform = stage == "PlaceCliffsUniform";
            _stageFolder = AccessTools.Field(component?.GetType(), "ResourceFolder")?.GetValue(component) as string;
        }

        internal static void StageFinished(string stage)
        {
            if (!_enabled || _stageOrder < 0 || _stageStart == null) return;
            _cliffsUniform = false;
            var now = Snapshot();

            var record = new Dictionary<string, object>
            {
                { "order", _stageOrder },
                { "type", _stageType },
                { "folder", _stageFolder },
            };
            var any = false;
            for (var i = 0; i < Names.Count; i++)
            {
                if (!Bound.Contains(i)) continue;
                var delta = now[i] - _stageStart[i];
                record[Names[i]] = delta;
                if (delta > 0) any = true;
            }
            _stageOrder = -1;
            // Only stages that ran a check get a row, or the file is 90 rows of zeroes.
            if (!any) return;

            _stages.Add(record);
            Trace.WriteJson("placer-counters.json", _stages);
        }

        private static long[] Snapshot()
        {
            var copy = new long[_counts.Length];
            for (var i = 0; i < copy.Length; i++) copy[i] = Interlocked.Read(ref _counts[i]);
            return copy;
        }

        private static void Bump(int counter) => Interlocked.Increment(ref _counts[counter]);

        // One method per counter: a Harmony postfix cannot be given a constant argument.
        private static void CountGetFactor() => Bump(GetFactor);
        private static void CountCanPass() => Bump(CanPass);
        private static void CountPrefabDecor() { if (!_cliffsUniform) Bump(Decor); }
        private static void CountPrefabFilters() { if (!_cliffsUniform) Bump(Filters); }
        private static void CountPrefabAnchors() { if (!_cliffsUniform) Bump(Anchors); }
        private static void CountPrefabChecks() { if (!_cliffsUniform) Bump(Checks); }
        private static void CountExtDecor() { if (_cliffsUniform) Bump(Decor); }
        private static void CountExtFilters() { if (_cliffsUniform) Bump(Filters); }
        private static void CountExtAnchors() { if (_cliffsUniform) Bump(Anchors); }
        private static void CountExtChecks() { if (_cliffsUniform) Bump(Checks); }
        private static void CountWater() => Bump(Water);
        private static void CountVolumes() => Bump(Volumes);
        private static void CountAddPrefab() => Bump(AddPrefab);
        private static void CountTier() => Bump(Tier);
        private static void CountDistanceScore() => Bump(DistanceScore);
        private static void CountHeightBlend() => Bump(HeightBlend);
        private static void CountPivotCall() => Bump(PivotCalls);
        private static void CountCliffSite() => Bump(CliffSites);

        private static void CountCliffBatch(PlaceCliffsUniform __instance)
        {
            if (_cliffBatch.GetValue(__instance) is ICollection batch)
                Interlocked.Add(ref _counts[CliffCandidates], batch.Count);
        }
    }
}
