using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Reflection;
using System.Threading;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Discovers and patches the generation pipeline.
    ///
    /// ProceduralComponent.Process(uint seed) is abstract and all 56 subclasses declare their own
    /// override, so patching the base method would intercept nothing — every override is patched
    /// individually. The subclass set is discovered reflectively because the stage names move
    /// between builds (build 286 has GenerateHeight, not the ApplyHeight older notes describe).
    /// </summary>
    internal static class StagePatches
    {
        private static int _order;

        /// <summary>
        /// The stage a dump running *inside* a stage should attribute itself to. Saved and restored
        /// around each frame rather than merely set, because MonumentNode and ProceduralObject
        /// frames nest inside a ProceduralComponent frame and the innermost one is the answer.
        /// -1 between stages.
        /// </summary>
        internal static int CurrentOrder = -1;

        internal static string CurrentStage;

        internal static readonly List<Type> StageTypes = new List<Type>();

        private sealed class Pending
        {
            internal int Order;
            internal long Ticks;
            internal Dictionary<string, object> Fields;
            /// `World.AddPrefab` calls before the stage ran; the record carries the delta.
            internal long? Placements;
            internal object SeedIn;
            internal int OuterOrder;
            internal string OuterStage;
        }

        internal static void Run(Harmony harmony)
        {
            Snapshots.Init();

            var prefix = new HarmonyMethod(Method(nameof(StagePrefix)));
            var postfix = new HarmonyMethod(Method(nameof(StagePostfix)));

            StageTypes.AddRange(Discover(typeof(ProceduralComponent), "Process"));
            Trace.Log("discovered " + StageTypes.Count + " ProceduralComponent stages");

            var patched = 0;
            foreach (var type in StageTypes)
                if (TryPatch(harmony, Declared(type, "Process"), prefix, postfix)) patched++;

            // Not abstract, so the base declaration is a real target; overrides are extra.
            var gates = 0;
            var gatePostfix = new HarmonyMethod(Method(nameof(ShouldRunPostfix)));
            foreach (var type in Discover(typeof(ProceduralComponent), "ShouldRun").Concat(new[] { typeof(ProceduralComponent) }).Distinct())
                if (TryPatch(harmony, Declared(type, "ShouldRun"), null, gatePostfix)) gates++;

            // MonumentNode.Process takes the seed BY REFERENCE and mutates it, so placement is a
            // sequential state chain — seedIn and seedOut are both recorded.
            var nodes = 0;
            foreach (var type in Discover(typeof(MonumentNode), "Process").Concat(new[] { typeof(MonumentNode) }).Distinct())
                if (TryPatch(harmony, Declared(type, "Process"), prefix, postfix)) nodes++;

            var objects = 0;
            foreach (var type in Discover(typeof(ProceduralObject), "Process").Concat(new[] { typeof(ProceduralObject) }).Distinct())
                if (TryPatch(harmony, Declared(type, "Process"), prefix, postfix)) objects++;
            // 27148878: on a cached world ProcessProceduralObjects calls ProcessCached instead, which
            // no procobj trace observes — say so rather than write empty dumps.
            foreach (var type in Discover(typeof(ProceduralObject), "ProcessCached").Concat(new[] { typeof(ProceduralObject) }).Distinct())
                TryPatch(harmony, Declared(type, "ProcessCached"), new HarmonyMethod(Method(nameof(ProcessCachedPrefix))), null);

            Trace.Log($"patched {patched} stages, {gates} ShouldRun, {nodes} MonumentNode, {objects} ProceduralObject");

            // Isolated: an optional trace that throws while resolving a target must not take the
            // rest with it. MonumentDump once did exactly that and cost a full 4500 capture, by
            // silently skipping Baseline and so the run.s prefab dump.
            foreach (var patch in new (string, Action<Harmony>)[]
            {
                // A failure here leaves overrides-applied.json absent, which probe-run.ps1 audits.
                ("overrides", Overrides.Patch),
                ("erosion", ErosionTrace.Patch),
                ("normal", NormalTrace.Patch),
                ("height", HeightTrace.Patch),
                ("monument trace", MonumentTrace.Patch),
                ("monument score", MonumentScoreTrace.Patch),
                ("monument dump", MonumentDump.Patch),
                ("asset rules", AssetRuleSweep.Patch),
                ("placement matrix", PlacementMatrixDump.Patch),
                ("procedural object alpha", ProceduralObjectAlpha.Patch),
                ("procedural object trace", ProceduralObjectTrace.Patch),
                ("procedural water trace", ProceduralWaterTrace.Patch),
                // After the stage patches: DecorDump discovers its targets from StageTypes.
                ("decor dump", DecorDump.Patch),
                ("dungeon dump", DungeonDump.Patch),
                ("env volume dump", EnvironmentVolumeDump.Patch),
                // Always on, and cheap: without it a stage that is not the first loader of its
                // ResourceFolder cannot be scored from an -AllStages trace at all.
                ("placement counter", PlacementCounter.Patch),
                ("spawn rotation", SpawnRotationTrace.Patch),
                ("costmap trace", CostmapTrace.Patch),
                ("cliff chain", CliffChainTrace.Patch),
                ("roadside trace", RoadsideTrace.Patch),
                ("placer counters", PlacerCounters.Patch),
                ("baseline", Baseline.Patch),
            })
            {
                try { patch.Item2(harmony); }
                catch (Exception ex) { Trace.Warn(patch.Item1 + " patch failed — " + ex.Message); }
            }
        }

        /// <summary>Non-abstract declarations of <paramref name="method"/> on subclasses of <paramref name="baseType"/>.</summary>
        private static List<Type> Discover(Type baseType, string method) =>
            baseType.Assembly.GetTypes()
                .Where(t => t != baseType && baseType.IsAssignableFrom(t))
                .Where(t => Declared(t, method) != null)
                .OrderBy(t => t.FullName, StringComparer.Ordinal)
                .ToList();

        private static MethodInfo Declared(Type type, string name)
        {
            var method = type.GetMethod(name,
                BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly);
            return method == null || method.IsAbstract ? null : method;
        }

        private static bool TryPatch(Harmony harmony, MethodInfo target, HarmonyMethod prefix, HarmonyMethod postfix)
        {
            if (target == null) return false;

            try
            {
                harmony.Patch(target, prefix, postfix);
                return true;
            }
            catch (Exception ex)
            {
                Trace.Warn("cannot patch " + target.DeclaringType?.Name + "::" + target.Name + " — " + ex.Message);
                return false;
            }
        }

        private static MethodInfo Method(string name) =>
            typeof(StagePatches).GetMethod(name, BindingFlags.Static | BindingFlags.NonPublic);

        /// <summary>
        /// Fields are read here, not in the postfix: a stage is free to mutate its own state while
        /// running, and the pre-run values are the ones a port has to reproduce.
        /// </summary>
        private static void StagePrefix(object __instance, object[] __args, out object __state)
        {
            var pending = new Pending
            {
                Order = Interlocked.Increment(ref _order) - 1,
                Ticks = Stopwatch.GetTimestamp(),
                OuterOrder = CurrentOrder,
                OuterStage = CurrentStage,
            };
            CurrentOrder = pending.Order;
            CurrentStage = __instance?.GetType().Name;

            // So a capture that never reaches Save still carries world.json. Idempotent.
            Baseline.EnsureConfig();

            try { Overrides.ApplyStage(__instance, pending.Order); }
            catch (Exception ex) { Trace.Warn("overrides failed for " + __instance?.GetType().Name + " — " + ex.Message); }

            try
            {
                pending.Fields = FieldWalker.Instances(__instance);
                if (__args != null && __args.Length > 0) pending.SeedIn = __args[0];
            }
            catch (Exception ex)
            {
                Trace.Warn("field dump failed for " + __instance?.GetType().Name + " — " + ex.Message);
            }

            Snapshots.Before(pending.Order, __instance?.GetType().Name, __instance is ProceduralComponent);
            // Driven from here rather than from its own Harmony patch: a second patch on an
            // already-patched Process installs cleanly and never fires.
            ProceduralObjectAlpha.Observe(__instance, pending.Order, pending.OuterOrder);
            ProceduralObjectTrace.Observe(__instance);
            ProceduralWaterTrace.Observe(__instance);
            // Needs a live Unity runtime, so the first stage is the earliest safe moment.
            SlerpTrace.Run();
            GjkTrace.Run();
            RaycastTrace.Run();
            QuatTrace.Run();
            NormalTrace.StageStarted(__instance?.GetType().Name);
            HeightTrace.StageStarted(__instance?.GetType().Name);
            MonumentTrace.StageStarted(__instance?.GetType().Name, __instance, pending.Order);
            MonumentScoreTrace.StageStarted(__instance?.GetType().Name, __instance, pending.Order);
            PlacerCounters.StageStarted(__instance?.GetType().Name, __instance, pending.Order);
            RoadsideTrace.StageStarted(__instance?.GetType().Name, pending.Order);
            EnvironmentVolumeDump.StageStarted(__instance?.GetType().Name, pending.Order, __instance is ProceduralComponent);
            // Same tier guard, same reason: the chain only runs inside PlaceCliffs, which is a
            // ProceduralComponent, and clearing per nested object would drop the stage's own rows.
            CliffChainTrace.StageStarted(__instance?.GetType().Name, pending.Order, __instance is ProceduralComponent);
            pending.Placements = PlacementCounter.Count;
            __state = pending;
        }

        /// <summary>
        /// declaredOn distinguishes a real second scene instance from one logical stage seen twice:
        /// PlaceJungleVines overrides PlaceDecorUniform.Process and calls base, so both patches fire
        /// for a single invocation. Same instance type + same seed + different declaredOn = one stage.
        /// </summary>
        private static void StagePostfix(object __instance, object[] __args, object __state, MethodBase __originalMethod)
        {
            try
            {
                var pending = __state as Pending;
                if (pending == null) return;
                CurrentOrder = pending.OuterOrder;
                CurrentStage = pending.OuterStage;

                var ms = (Stopwatch.GetTimestamp() - pending.Ticks) * 1000.0 / Stopwatch.Frequency;

                // Before the record is written, so a crashed run still pairs snapshot with stage.
                NormalTrace.StageFinished(__instance?.GetType().Name);
                HeightTrace.StageFinished(__instance?.GetType().Name);
                MonumentTrace.StageFinished(__instance?.GetType().Name);
                MonumentScoreTrace.StageFinished(__instance?.GetType().Name);
                PlacerCounters.StageFinished(__instance?.GetType().Name);
                RoadsideTrace.StageFinished(__instance?.GetType().Name);
                // Both lanes appended a StageFinished hook here; this is the union. The
                // EnvironmentVolumeDump signature is main's two-argument one, which comes with that
                // file.
                EnvironmentVolumeDump.StageFinished(__instance?.GetType().Name, __instance is ProceduralComponent);
                PlacementMatrixDump.StageFinished();
                CliffChainTrace.StageFinished(__instance?.GetType().Name, __instance is ProceduralComponent);
                ProceduralObjectAlpha.StageFinished(__instance?.GetType().Name);
                ProceduralObjectTrace.StageFinished(__instance?.GetType().Name);
                ProceduralWaterTrace.StageFinished(__instance?.GetType().Name);
                SpawnRotationTrace.StageFinished(__instance?.GetType().Name);
                Snapshots.After(pending.Order, __instance?.GetType().Name, __instance is ProceduralComponent);

                Trace.Stage(new Dictionary<string, object>
                {
                    { "kind", "stage" },
                    { "order", pending.Order },
                    { "type", __instance?.GetType().FullName },
                    { "declaredOn", __originalMethod?.DeclaringType?.FullName },
                    { "seedIn", pending.SeedIn },
                    { "seedOut", __args != null && __args.Length > 0 ? __args[0] : null },
                    { "ms", Math.Round(ms, 3) },
                    // World.AddPrefab calls this stage made. null (not 0) if the counter did not
                    // patch, so a scorer cannot read "no placements" from "not counted". The outer
                    // record of a subclass/base pair includes the inner one's — see PlacementCounter.
                    { "addPrefab", Delta(PlacementCounter.Count, pending.Placements) },
                    { "fields", pending.Fields },
                });
            }
            catch (Exception ex)
            {
                Trace.Warn("stage record failed — " + ex.Message);
            }
        }

        /// Null in, null out — an uncounted stage must not report zero placements.
        private static object Delta(long? after, long? before) =>
            after.HasValue && before.HasValue ? (object)(after.Value - before.Value) : null;

        private static bool _warnedCached;

        private static void ProcessCachedPrefix()
        {
            if (_warnedCached) return;
            _warnedCached = true;
            Trace.Warn("World.Cached: ProceduralObject.ProcessCached ran instead of Process — procobj traces and " +
                       "stages.jsonl object records are EMPTY on this run");
        }

        private static void ShouldRunPostfix(object __instance, bool __result)
        {
            try
            {
                Trace.Stage(new Dictionary<string, object>
                {
                    { "kind", "shouldRun" },
                    { "order", Interlocked.Increment(ref _order) - 1 },
                    { "type", __instance?.GetType().FullName },
                    { "result", __result },
                });
            }
            catch (Exception ex)
            {
                Trace.Warn("shouldRun record failed — " + ex.Message);
            }
        }
    }
}
