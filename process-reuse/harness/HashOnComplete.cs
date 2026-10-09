using System;
using System.Collections;
using System.Diagnostics;
using System.Reflection;
using HarmonyLib;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Hashes one generated world and reports it. This is the shared instrument behind the
    /// restore-correctness test: a cold boot and a CRIU restore must produce the same digest for the
    /// same seed, so both sides have to compute it by the same code path — see ../README.md.
    ///
    /// Enabled by MAPX_HASH=1. Composes with MAPX_BARRIER (park, restore, inject a seed, then hash);
    /// MAPX_RERUN does its own hashing per run and takes precedence.
    /// </summary>
    internal static class HashOnComplete
    {
        private static bool _hash;
        private static object _worldSetup;

        internal static void Init()
        {
            _hash = Environment.GetEnvironmentVariable("MAPX_HASH") == "1";
            if (_hash) Log.Info("hash-on-complete armed");
        }

        /// <summary>
        /// Also drives the barrier, which parks before the first MoveNext. Both need to wrap the
        /// same enumerator, and two postfixes each replacing __result would fight over it.
        /// </summary>
        internal static bool Armed => _hash || Barrier.Armed;

        internal static void Patch(Harmony harmony)
        {
            if (!Armed) return;

            if (_hash)
            {
                // Hashing reads TerrainMeta and World.SpawnedPrefabs after the pipeline finishes,
                // and InitCoroutine's last act is to destroy itself. Guarding that keeps the scene
                // intact while the digest is taken; the runner kills the process straight after.
                DestroyGuard.Patch(harmony);
                StageLog.Patch(harmony);
            }

            var target = typeof(WorldSetup).GetMethod("InitCoroutine",
                BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
            if (target == null)
            {
                Log.Result("ABORT — WorldSetup.InitCoroutine not found");
                Log.Result("DONE");
                _hash = false;
                return;
            }

            harmony.Patch(target,
                prefix: new HarmonyMethod(typeof(HashOnComplete).GetMethod(nameof(Prefix), BindingFlags.Static | BindingFlags.NonPublic)),
                postfix: new HarmonyMethod(typeof(HashOnComplete).GetMethod(nameof(Postfix), BindingFlags.Static | BindingFlags.NonPublic)));

            Log.Info("hash-on-complete patched WorldSetup.InitCoroutine");
        }

        private static void Prefix(object __instance)
        {
            _worldSetup = __instance;
            if (_hash) DestroyGuard.Protect(__instance);
        }

        /// <summary>InitCoroutine is an iterator — a plain postfix fires at enumerator creation.</summary>
        private static void Postfix(ref IEnumerator __result)
        {
            __result = Wrap(__result);
        }

        private static IEnumerator Wrap(IEnumerator inner)
        {
            // Before the first MoveNext, so the coroutine body — including TerrainMeta.Init, which
            // derives the world's axis angles from World.Seed — has not run yet.
            Barrier.Park();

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
                    Log.Result("CRASH — " + ex.GetType().Name + ": " + ex.Message);
                    Log.Info(ex.ToString());
                    Log.Result("DONE");
                    yield break;
                }
                yield return current;
            }

            if (_hash) Report(clock.Elapsed.TotalSeconds);
            else Log.Result("DONE");
        }

        private static void Report(double seconds)
        {
            WorldHash hash;
            try
            {
                hash = WorldHash.Capture();
            }
            catch (Exception ex)
            {
                Log.Warn("hash failed — " + ex);
                Log.Result("HASH FAILED");
                Log.Result("DONE");
                return;
            }

            var stages = StageLog.Take();
            StageGate.Report();

            Log.Result($"WORLD seed={World.Seed} size={World.Size} seconds={seconds:F1} " +
                       $"digest={hash.Digest} game={hash.GameChecksum} " +
                       $"bytes={hash.BytesHashed} prefabs={hash.PrefabCount} " +
                       $"trustworthy={hash.Trustworthy}");
            Log.Result($"STAGES count={stages.Length} digest={StageLog.Digest(stages)}");

            // Seed-derived state that a restored image could be carrying from the seed it was booted
            // with. Compared between a cold boot and a restore of the same seed to name the leak.
            Log.Result($"STATE salt={World.Salt} loot={TerrainMeta.LootAxisAngle} " +
                       $"biome={TerrainMeta.BiomeAxisAngle} " +
                       $"pos={TerrainMeta.Position} size3={TerrainMeta.Size}");

            foreach (var part in hash.Parts) Log.Info("  " + part.Key + "=" + part.Value);
            Log.Info("  sequence: " + string.Join(" ", stages));

            Log.Result("DONE");
        }
    }
}
