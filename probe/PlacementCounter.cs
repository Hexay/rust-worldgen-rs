using System;
using System.Threading;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// `World.AddPrefab` calls, counted globally and always on.
    ///
    /// This exists to close a capture-profile gap, not to measure anything new. `prefabs.json`
    /// records every placement's id and position but **no stage order**, so a stage that is not the
    /// first to load its `ResourceFolder` cannot have its own block found inside the folder's run —
    /// two `PlaceCliffs` instances both load `decor/cliff_coastal`, and scoring the second one
    /// against the first one's placements is a plausible measurement of the wrong thing.
    ///
    /// The offset used to come from `placer-counters.json`, which only the `-Placers` profile writes,
    /// while every map the scorer needs only exists in an `-AllStages` capture. The two profiles are
    /// mutually exclusive by design, so no single trace could score such a stage end to end. One
    /// counter in the stage record removes the dependency: it is per stage, always present, and
    /// costs one interlocked increment per placement — thousands of times per run, not millions,
    /// which is why this is not gated behind an environment variable the way
    /// <see cref="PlacerCounters"/> is.
    ///
    /// <b>The nesting caveat, and it is load-bearing.</b> A subclass that overrides `Process` and
    /// calls `base` emits two stage records for one invocation (`PlaceJungleVines`,
    /// `PlaceWaterTreatmentPipes` — see docs/spec/STAGE-GRAPH.md). Both records bracket the same placements, so
    /// the outer record's count *includes* the inner one's and a consumer summing both double-counts.
    /// The documented rule separates them: same type + same `seedIn` + different `declaredOn` is one
    /// stage, and only one of the two records should be counted.
    /// </summary>
    internal static class PlacementCounter
    {
        private static long _count;
        private static bool _enabled;

        /// <summary>Total `World.AddPrefab` calls so far, or -1 if the patch did not take — which is
        /// reported as null rather than as a zero, so a consumer cannot read "no placements" from
        /// "not counted".</summary>
        internal static long? Count => _enabled ? Interlocked.Read(ref _count) : (long?)null;

        internal static void Patch(Harmony harmony)
        {
            var patched = 0;
            foreach (var method in typeof(World).GetMethods())
            {
                if (method.Name != "AddPrefab") continue;
                try
                {
                    harmony.Patch(method, null,
                        new HarmonyMethod(AccessTools.Method(typeof(PlacementCounter), nameof(Count1))));
                    patched++;
                }
                catch (Exception ex) { Trace.Warn("placement counter: AddPrefab — " + ex.Message); }
            }

            if (patched == 0)
            {
                // Loud, because the silent alternative is every stage record carrying addPrefab 0
                // and a scorer trusting it.
                Trace.Warn("placement counter: no World.AddPrefab overload patched — stage records "
                    + "will report addPrefab null and shared-folder stages stay unscorable");
                return;
            }
            _enabled = true;
            Trace.Log("placement counter: enabled (" + patched + " AddPrefab overloads)");
        }

        private static void Count1() => Interlocked.Increment(ref _count);
    }
}
