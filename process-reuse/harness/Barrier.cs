using System;
using System.IO;
using System.Threading;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Step 2 (CRIU) support: parks the process at the top of WorldSetup.InitCoroutine, after Unity
    /// boot and asset warmup — the expensive part worth checkpointing — and before anything reads
    /// World.Seed.
    ///
    /// Also solves seed injection. A restored image has World.Seed baked in and its environment
    /// restored with it, so the seed has to arrive through the filesystem after restore: the barrier
    /// blocks until MAPX_BARRIER_FILE appears, reads a seed from it, and applies it.
    ///
    /// The park point is load-bearing, and getting it wrong is silent. Parking at the first
    /// ProceduralComponent.ShouldRun looked equivalent and was not: TerrainMeta.Init runs earlier in
    /// InitCoroutine and derives LootAxisAngle/BiomeAxisAngle from World.Seed, so every map restored
    /// from that image carried the image seed's axes. It reproduced perfectly and was wrong —
    /// restore + seed B gave 373 prefabs against a cold boot's 389.
    ///
    /// Enabled by MAPX_BARRIER=1. Independent of MAPX_RERUN — the two experiments do not compose.
    /// </summary>
    internal static class Barrier
    {
        private const int PollMilliseconds = 100;

        private static string _file;
        private static bool _armed;
        private static int _fired;

        internal static bool Armed => _armed;

        internal static void Init()
        {
            if (Environment.GetEnvironmentVariable("MAPX_BARRIER") != "1") return;

            _file = Environment.GetEnvironmentVariable("MAPX_BARRIER_FILE");
            if (string.IsNullOrEmpty(_file))
                _file = Path.Combine(Directory.GetCurrentDirectory(), "mapx-rerun", "seed");

            try { if (File.Exists(_file)) File.Delete(_file); } catch { }

            _armed = true;
            Log.Info("barrier armed — will park before stage 0, watching " + _file);
        }

        /// <summary>
        /// Blocks until a seed arrives and applies it. Called from the InitCoroutine wrapper before
        /// its first MoveNext, so the coroutine body has not run yet.
        /// </summary>
        internal static void Park()
        {
            if (!_armed || Interlocked.Exchange(ref _fired, 1) == 1) return;

            Log.Result("BARRIER READY — checkpoint now; waiting for " + _file);

            while (!File.Exists(_file)) Thread.Sleep(PollMilliseconds);

            uint seed;
            try
            {
                // Written by the restore script; retried because the write is not atomic and the
                // poll above can observe a zero-length file.
                var text = ReadWithRetry();
                seed = uint.Parse(text.Trim());
            }
            catch (Exception ex)
            {
                Log.Warn("barrier seed unreadable, continuing with World.Seed — " + ex.Message);
                return;
            }

            World.InitSeed(seed);
            Log.Result("BARRIER RELEASED seed=" + seed);
        }

        private static string ReadWithRetry()
        {
            for (var attempt = 0; attempt < 20; attempt++)
            {
                try
                {
                    var text = File.ReadAllText(_file);
                    if (!string.IsNullOrWhiteSpace(text)) return text;
                }
                catch (IOException) { }
                Thread.Sleep(PollMilliseconds);
            }
            throw new IOException("barrier file never became readable: " + _file);
        }
    }
}
