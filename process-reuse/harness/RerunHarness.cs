using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Threading;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Drives WorldSetup.InitCoroutine once per seed in MAPX_RERUN and compares the resulting
    /// worlds. See ../README.md for what the test proves and why the control run comes first.
    ///
    /// Inert unless MAPX_RERUN is set, so the DLL can sit in HarmonyMods during ordinary captures.
    /// </summary>
    public sealed class RerunHarness : IHarmonyModHooks
    {
        private const string HarmonyId = "dev.mapexplorer.rerun";

        private static uint[] _plan;
        private static uint _size;
        private static readonly List<WorldHash> Results = new List<WorldHash>();
        private static readonly List<double> Seconds = new List<double>();
        private static readonly List<string[]> Stages = new List<string[]>();
        private static object _worldSetup;
        private static bool _driving;
        private static bool _crashed;

        private Harmony _harmony;

        public void OnLoaded(OnHarmonyModLoadedArgs args)
        {
            try
            {
                Log.Init(Path.Combine(Directory.GetCurrentDirectory(), "mapx-rerun"));

                _plan = ParsePlan(Environment.GetEnvironmentVariable("MAPX_RERUN"));
                Barrier.Init();
                HashOnComplete.Init();
                StageGate.Init();

                if (_plan == null && !Barrier.Armed && !HashOnComplete.Armed && !StageGate.Armed)
                {
                    Log.Info("MAPX_RERUN, MAPX_BARRIER, MAPX_HASH and MAPX_STAGES all unset — harness inert");
                    return;
                }

                _harmony = new Harmony(HarmonyId);

                // Independent of how generation is driven — a gated boot with no hashing is a valid
                // way to time a truncated pipeline.
                StageGate.Patch(_harmony);

                if (_plan != null)
                {
                    Log.Info("plan: " + string.Join(",", Array.ConvertAll(_plan, s => s.ToString())));

                    // Fail fast. Without the guard WorldSetup destroys itself after run 0 and run 1
                    // generates against a dead GameObject, which hangs rather than erroring — the
                    // runner then sits until its timeout with nothing to show for it.
                    if (!DestroyGuard.Patch(_harmony))
                    {
                        Log.Result("ABORT — teardown is unguarded, a plan would hang after run 0 (blocker 1)");
                        Log.Result("DONE");
                        return;
                    }

                    PatchInitCoroutine();
                    StageLog.Patch(_harmony);
                    TeardownGuard.Patch(_harmony);
                }
                else
                {
                    // Plan mode hashes per run itself and never parks. Hash-on-complete covers the
                    // single-generation cases — cold-boot ground truth, and a CRIU restore — and
                    // owns the barrier, since both have to wrap the same enumerator.
                    HashOnComplete.Patch(_harmony);
                }
            }
            catch (Exception ex)
            {
                Log.Warn("load failed: " + ex);
            }
        }

        private static uint[] ParsePlan(string raw)
        {
            if (string.IsNullOrEmpty(raw)) return null;

            var parts = raw.Split(new[] { ',' }, StringSplitOptions.RemoveEmptyEntries);
            var plan = new List<uint>();
            foreach (var part in parts)
            {
                if (uint.TryParse(part.Trim(), out var seed)) plan.Add(seed);
                else Log.Warn("ignoring unparseable seed '" + part + "'");
            }
            return plan.Count >= 2 ? plan.ToArray() : null;
        }

        private void PatchInitCoroutine()
        {
            var target = typeof(WorldSetup).GetMethod("InitCoroutine",
                BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
            if (target == null) throw new InvalidOperationException("WorldSetup.InitCoroutine not found");

            _harmony.Patch(target,
                prefix: new HarmonyMethod(typeof(RerunHarness).GetMethod(nameof(InitPrefix), BindingFlags.Static | BindingFlags.NonPublic)),
                postfix: new HarmonyMethod(typeof(RerunHarness).GetMethod(nameof(InitPostfix), BindingFlags.Static | BindingFlags.NonPublic)));

            Log.Info("patched WorldSetup.InitCoroutine");
        }

        private static void InitPrefix(object __instance)
        {
            if (_driving) return;   // our own re-entry; originals were captured on the boot call

            _worldSetup = __instance;
            _size = World.Size;
            WorldReset.CaptureOriginals(__instance);
            DestroyGuard.Protect(__instance);
        }

        /// <summary>
        /// InitCoroutine is an iterator, so a plain postfix fires when the enumerator is created,
        /// not when generation finishes. The returned enumerator is replaced with one that runs it
        /// to completion and then drives the rest of the plan.
        /// </summary>
        private static void InitPostfix(ref IEnumerator __result)
        {
            if (_driving) return;
            __result = Drive(__result);
        }

        private static IEnumerator Drive(IEnumerator boot)
        {
            _driving = true;

            var enumerators = new List<IEnumerator> { boot };
            var run = 0;
            while (true)
            {
                foreach (var step in Pump(enumerators[run], run)) yield return step;
                if (_crashed) break;

                run++;
                if (run >= _plan.Length) break;

                WorldReset.Prepare(_worldSetup, _plan[run], _size);
                WorldReset.LogTerrainState("before run " + run);

                var method = typeof(WorldSetup).GetMethod("InitCoroutine",
                    BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
                enumerators.Add((IEnumerator)method.Invoke(_worldSetup, new object[] { default(CancellationToken) }));
            }

            Verdict();
        }

        /// <summary>
        /// Drives one generation, recording it on completion. MoveNext is wrapped but the yield is
        /// not — C# forbids yielding inside try/catch — so an exception mid-generation is reported
        /// and ends the plan instead of killing the coroutine silently and hanging the runner.
        /// </summary>
        private static IEnumerable Pump(IEnumerator inner, int index)
        {
            var clock = Stopwatch.StartNew();
            StageLog.Begin();
            StageGate.Begin();
            while (true)
            {
                object current;
                try
                {
                    if (!inner.MoveNext()) break;
                    current = inner.Current;
                }
                catch (Exception ex)
                {
                    _crashed = true;
                    Log.Result($"CRASH run={index} seed={_plan[index]} after {clock.Elapsed.TotalSeconds:F1}s — " +
                               ex.GetType().Name + ": " + ex.Message);
                    Log.Info(ex.ToString());
                    WorldReset.LogTerrainState("at crash in run " + index);
                    yield break;
                }
                yield return current;
            }

            WorldReset.LogTerrainState("after run " + index);
            Record(index, clock.Elapsed.TotalSeconds);
        }

        private static void Record(int index, double seconds)
        {
            WorldHash hash;
            try
            {
                hash = WorldHash.Capture();
            }
            catch (Exception ex)
            {
                Log.Warn("hash failed for run " + index + " — " + ex);
                hash = new WorldHash { Digest = "FAILED", GameChecksum = "" };
            }

            var stages = StageLog.Take();
            Stages.Add(stages);
            StageGate.Report();
            Log.Result($"run={index} stages={stages.Length} stageDigest={StageLog.Digest(stages)}");
            Log.Info($"  run={index} sequence: " + string.Join(" ", stages));

            Results.Add(hash);
            Seconds.Add(seconds);

            Log.Result($"run={index} seed={_plan[index]} seconds={seconds:F1} " +
                       $"digest={hash.Digest} game={hash.GameChecksum} " +
                       $"bytes={hash.BytesHashed} prefabs={hash.PrefabCount} " +
                       $"trustworthy={hash.Trustworthy}");

            foreach (var part in hash.Parts)
                Log.Info($"  run={index} {part.Key}={part.Value}");
        }

        /// <summary>
        /// Compares every pair of runs that used the same seed. An untrustworthy digest is reported
        /// as INVALID, never as a match — an empty world matches another empty world.
        /// </summary>
        private static void Verdict()
        {
            var compared = 0;
            var mismatched = 0;

            // Results is short when a run crashed; comparing against a missing run would throw here
            // and lose the crash report that is the actual finding.
            for (var i = 0; i < Results.Count; i++)
            {
                for (var j = i + 1; j < Results.Count; j++)
                {
                    if (_plan[i] != _plan[j]) continue;

                    var a = Results[i];
                    var b = Results[j];

                    if (!a.Trustworthy || !b.Trustworthy)
                    {
                        Log.Result($"INVALID runs {i},{j} seed={_plan[i]} — digest does not cover a real world");
                        mismatched++;
                        continue;
                    }

                    compared++;
                    if (a.Digest == b.Digest)
                    {
                        Log.Result($"MATCH runs {i},{j} seed={_plan[i]}");
                        continue;
                    }

                    mismatched++;
                    Log.Result($"MISMATCH runs {i},{j} seed={_plan[i]}");

                    // A differing stage sequence means the two runs did not execute the same
                    // pipeline, so comparing their output maps says nothing about state leakage.
                    if (i < Stages.Count && j < Stages.Count)
                    {
                        var a2 = Stages[i];
                        var b2 = Stages[j];
                        var at = StageLog.FirstDivergence(a2, b2);
                        if (at < 0)
                        {
                            Log.Result($"  stage sequences IDENTICAL ({a2.Length} stages) — same pipeline, different output");
                        }
                        else
                        {
                            Log.Result($"  stage sequences DIVERGE at index {at} ({a2.Length} vs {b2.Length} stages) — " +
                                       "the runs did not execute the same pipeline");
                            Log.Result($"    run {i}: {(at < a2.Length ? a2[at] : "<end>")}");
                            Log.Result($"    run {j}: {(at < b2.Length ? b2[at] : "<end>")}");
                        }
                    }
                    foreach (var part in a.Parts)
                    {
                        b.Parts.TryGetValue(part.Key, out var other);
                        if (part.Value != other)
                            Log.Result($"  diverged {part.Key}: {part.Value} != {other}");
                    }
                }
            }

            if (_crashed)
                Log.Result($"INCOMPLETE — {Results.Count} of {_plan.Length} runs finished; see the CRASH line above");
            else if (compared == 0 && mismatched == 0)
                Log.Result("NO-COMPARISON — the plan repeats no seed; use e.g. MAPX_RERUN=1337,4242,1337");

            Log.Result(!_crashed && mismatched == 0 && compared > 0 ? "VERDICT GREEN" : "VERDICT RED");
            Log.Result("DONE");
        }

        public void OnUnloaded(OnHarmonyModUnloadedArgs args)
        {
            try
            {
                _harmony?.UnpatchAll(HarmonyId);
                Log.Close();
            }
            catch (Exception ex)
            {
                Log.Warn("unload failed: " + ex);
            }
        }
    }
}
