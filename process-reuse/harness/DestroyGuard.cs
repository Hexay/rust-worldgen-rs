using System;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Blocker 1: InitCoroutine ends with GameManager.Destroy(base.gameObject). WorldSetup destroys
    /// itself, and every ProceduralComponent is a child of that GameObject — so without this the
    /// pipeline no longer exists by the time run 2 calls GetComponentsInChildren, and generation
    /// silently does nothing rather than failing.
    ///
    /// Scoped to exactly one GameObject. Everything else destroys normally.
    /// </summary>
    internal static class DestroyGuard
    {
        private static GameObject _protected;

        internal static void Protect(object worldSetup)
        {
            _protected = (worldSetup as Component)?.gameObject;
            Log.Info("protecting " + (_protected != null ? _protected.name : "<null>") + " from teardown");
        }

        /// <summary>Returns false if nothing was guarded; the caller must not run a plan in that case.</summary>
        internal static bool Patch(Harmony harmony)
        {
            var gameManager = AccessTools.TypeByName("GameManager");
            if (gameManager == null)
            {
                Log.Warn("GameManager not found — WorldSetup will destroy itself and run 2 will generate nothing");
                return false;
            }

            var prefix = new HarmonyMethod(typeof(DestroyGuard).GetMethod(
                nameof(DestroyPrefix), BindingFlags.Static | BindingFlags.NonPublic));

            var patched = 0;
            foreach (var method in gameManager.GetMethods(BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic))
            {
                if (method.Name != "Destroy") continue;

                var parameters = method.GetParameters();
                if (parameters.Length == 0 || parameters[0].ParameterType != typeof(GameObject)) continue;

                try
                {
                    harmony.Patch(method, prefix);
                    patched++;
                }
                catch (Exception ex)
                {
                    Log.Warn("cannot patch GameManager.Destroy — " + ex.Message);
                }
            }

            if (patched == 0) Log.Warn("no GameManager.Destroy(GameObject, ...) overload patched — see blocker 1");
            else Log.Info("guarded " + patched + " GameManager.Destroy overload(s)");
            return patched > 0;
        }

        /// <summary>
        /// __0 rather than a named parameter: Harmony binds prefix arguments by name, and the real
        /// signature is Destroy(GameObject instance, float delay). Naming it `gameObject` failed to
        /// patch, which cost a 20-minute run before the guard was even in effect.
        /// </summary>
        private static bool DestroyPrefix(GameObject __0)
        {
            if (_protected == null || __0 != _protected) return true;

            Log.Info("suppressed teardown of " + __0.name);
            return false;
        }
    }
}
