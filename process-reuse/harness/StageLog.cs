using System;
using System.Collections.Generic;
using System.Linq;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using HarmonyLib;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Records which ProceduralComponents actually ran, in order, per run.
    ///
    /// InitCoroutine builds its stage list with GetComponentsInChildren&lt;ProceduralComponent&gt; on
    /// the WorldSetup GameObject and gates each entry on ShouldRun(). Either can differ between runs
    /// without any error, and the only visible symptom is a different world — which is
    /// indistinguishable from the state leakage the A/B/A test is looking for.
    /// </summary>
    internal static class StageLog
    {
        private static readonly List<string> Current = new List<string>();
        private static readonly object Gate = new object();
        private static bool _hashMaps;

        internal static void Patch(Harmony harmony)
        {
            // Off by default: hashing six maps after all 91 stages costs seconds per run and is only
            // needed once a mismatch has to be localised.
            _hashMaps = Environment.GetEnvironmentVariable("MAPX_RERUN_STAGEHASH") == "1";
            if (_hashMaps) Log.Info("per-stage map hashing enabled");

            // Process is abstract on the base and overridden by every stage, so the base declaration
            // is not a patchable target — each override is patched individually, as in the probe.
            var baseType = typeof(ProceduralComponent);
            var targets = baseType.Assembly.GetTypes()
                .Where(t => t != baseType && baseType.IsAssignableFrom(t))
                .Select(t => t.GetMethod("Process",
                    BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly))
                .Where(m => m != null && !m.IsAbstract)
                .ToList();

            var prefix = new HarmonyMethod(typeof(StageLog).GetMethod(
                nameof(StagePrefix), BindingFlags.Static | BindingFlags.NonPublic));
            var postfix = new HarmonyMethod(typeof(StageLog).GetMethod(
                nameof(StagePostfix), BindingFlags.Static | BindingFlags.NonPublic));

            var patched = 0;
            foreach (var target in targets)
            {
                try { harmony.Patch(target, prefix, postfix); patched++; }
                catch (Exception ex) { Log.Warn("cannot patch " + target.DeclaringType?.Name + " — " + ex.Message); }
            }

            Log.Info($"stage log patched {patched} of {targets.Count} ProceduralComponent.Process overrides");
        }

        private static void StagePrefix(object __instance, object[] __args, out string __state)
        {
            var seed = __args != null && __args.Length > 0 ? Convert.ToString(__args[0]) : "?";
            __state = __instance?.GetType().Name + "@" + seed;
        }

        /// <summary>
        /// Recorded after the stage, with the terrain maps as they stand. The final maps reflect all
        /// 91 stages, so comparing only the end state says a run diverged but not where; this makes
        /// the first differing entry name the stage that caused it.
        /// </summary>
        private static void StagePostfix(string __state)
        {
            var entry = __state ?? "?";
            if (_hashMaps) entry += "|" + MapDigest();
            lock (Gate) Current.Add(entry);
        }

        /// <summary>
        /// Maps AND placed prefabs. Maps alone are not enough: a monument placed at a different
        /// position does not change the terrain until something reads it, so a map-only digest
        /// reports the first stage whose output happens to touch a map rather than the stage that
        /// actually diverged. The prefab count is reported separately so the two can be told apart.
        ///
        /// FNV-1a rather than SHA: this runs 91 times per stage-hashed run over ~9 MB.
        /// </summary>
        private static string MapDigest()
        {
            var hash = 14695981039346656037UL;
            foreach (var name in WorldHash.Maps) Fold(ref hash, WorldHash.MapBytes(name));

            var prefabCount = 0;
            try { Fold(ref hash, WorldHash.PrefabBytes(out prefabCount)); }
            catch { Fold(ref hash, null); }

            return hash.ToString("x16") + "p" + prefabCount;
        }

        private static void Fold(ref ulong hash, byte[] bytes)
        {
            if (bytes == null)
            {
                hash ^= 0xFFFF;
                hash *= 1099511628211UL;
                return;
            }

            foreach (var b in bytes)
            {
                hash ^= b;
                hash *= 1099511628211UL;
            }
        }

        internal static void Begin()
        {
            lock (Gate) Current.Clear();
        }

        /// <summary>Snapshot of the run just finished: count, digest, and the full ordered list.</summary>
        internal static string[] Take()
        {
            lock (Gate)
            {
                var stages = Current.ToArray();
                Current.Clear();
                return stages;
            }
        }

        internal static string Digest(string[] stages)
        {
            using (var sha = SHA256.Create())
            {
                var hash = sha.ComputeHash(Encoding.UTF8.GetBytes(string.Join("\n", stages)));
                var builder = new StringBuilder();
                foreach (var b in hash) builder.Append(b.ToString("x2"));
                return builder.ToString().Substring(0, 16);
            }
        }

        /// <summary>Index of the first position where the two sequences differ, or -1.</summary>
        internal static int FirstDivergence(string[] a, string[] b)
        {
            var shared = Math.Min(a.Length, b.Length);
            for (var i = 0; i < shared; i++)
                if (a[i] != b[i]) return i;
            return a.Length == b.Length ? -1 : shared;
        }
    }
}
