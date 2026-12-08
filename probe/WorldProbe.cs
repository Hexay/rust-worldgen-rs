using System;
using System.IO;
using System.Reflection;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Entry point. HarmonyLoader instantiates the single IHarmonyModHooks implementation in the
    /// assembly and calls OnLoaded, which happens before asset warmup and therefore before
    /// worldgen — verified against talos-server.log.
    ///
    /// This mod only observes and writes files. It opens no sockets and changes no generation
    /// behaviour; a trace that perturbed the world it measured would be worthless. The one
    /// exception is opt-in and self-labelling: MAPX_OVERRIDES (see Overrides).
    /// </summary>
    public sealed class WorldProbe : IHarmonyModHooks
    {
        private const string HarmonyId = "dev.mapexplorer.worldprobe";

        private Harmony _harmony;

        public void OnLoaded(OnHarmonyModLoadedArgs args)
        {
            try
            {
                Trace.Init(ResolveModDirectory());
                Trace.Log("loaded — output root " + ResolveModDirectory());

                _harmony = new Harmony(HarmonyId);
                StagePatches.Run(_harmony);
            }
            catch (Exception ex)
            {
                // Never take the server down. A probe that crashes the host traces nothing.
                Trace.Warn("load failed: " + ex);
            }
        }

        /// <summary>
        /// HarmonyLoader loads the assembly from a byte array, so Location is empty and
        /// Path.GetDirectoryName("") throws. The server's working directory is its root.
        /// </summary>
        private static string ResolveModDirectory()
        {
            var location = Assembly.GetExecutingAssembly().Location;
            if (!string.IsNullOrEmpty(location))
            {
                var directory = Path.GetDirectoryName(location);
                if (!string.IsNullOrEmpty(directory)) return directory;
            }

            return Path.Combine(Directory.GetCurrentDirectory(), "HarmonyMods");
        }

        public void OnUnloaded(OnHarmonyModUnloadedArgs args)
        {
            try
            {
                _harmony?.UnpatchAll(HarmonyId);
                // Covers the run that never reached WorldSerialization.Save.
                Trace.Finish();
                Trace.Close();
                Trace.Log("unloaded cleanly");
            }
            catch (Exception ex)
            {
                Trace.Warn("unload failed: " + ex);
            }
        }
    }
}
