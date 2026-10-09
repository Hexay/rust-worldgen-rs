using System;
using System.Collections;
using System.Reflection;
using HarmonyLib;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Blocker 6. InitCoroutine's cleanup unloads the monument bundles and asset scenes, then
    /// invalidates the prefab caches. The next run reloads them — but not identically: the first
    /// divergence between two same-seed runs is PlaceMonuments, with every one of the 48 stages
    /// before it producing byte-identical maps.
    ///
    /// In a process that is about to generate again there is no reason to unload at all, so both
    /// unloads are suppressed for the duration of a plan and the prefabs simply stay resident. That
    /// costs memory, which is the trade process reuse exists to make.
    /// </summary>
    internal static class TeardownGuard
    {
        internal static void Patch(Harmony harmony)
        {
            Suppress(harmony, "FileSystemBackend", "UnloadBundles", nameof(SkipReturningList));
            Suppress(harmony, "AssetBundleBackend", "UnloadAssetScenes", nameof(SkipReturningEnumerator));
        }

        private static void Suppress(Harmony harmony, string typeName, string methodName, string replacement)
        {
            var type = AccessTools.TypeByName(typeName);
            if (type == null)
            {
                Log.Warn($"{typeName} not found — {methodName} will run and monuments may not reload identically");
                return;
            }

            var patched = 0;
            foreach (var method in type.GetMethods(BindingFlags.Instance | BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic))
            {
                if (method.Name != methodName || method.IsAbstract) continue;

                try
                {
                    harmony.Patch(method, new HarmonyMethod(typeof(TeardownGuard).GetMethod(
                        replacement, BindingFlags.Static | BindingFlags.NonPublic)));
                    patched++;
                }
                catch (Exception ex)
                {
                    Log.Warn($"cannot suppress {typeName}.{methodName} — {ex.Message}");
                }
            }

            Log.Info($"suppressed {patched} {typeName}.{methodName} overload(s)");
        }

        /// <summary>
        /// An empty list, not null: the caller iterates the result to invalidate each returned asset,
        /// and a null would turn a suppressed unload into a NullReferenceException.
        /// </summary>
        private static bool SkipReturningList(ref object __result)
        {
            __result = new System.Collections.Generic.List<string>();
            return false;
        }

        private static bool SkipReturningEnumerator(ref object __result)
        {
            __result = Empty();
            return false;
        }

        private static IEnumerator Empty()
        {
            yield break;
        }
    }
}
