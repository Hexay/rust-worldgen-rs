using System;
using System.Collections.Generic;
using System.Reflection.Emit;
using HarmonyLib;
using Unity.Collections;
using Unity.Jobs;
using Unity.Mathematics;
using static MapExplorer.WorldProbe.ILAnchors;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Per-iteration ground truth for GenerateErosion's 512-iteration loop: which iteration a port
    /// first went wrong in. See PORT-SPEC §8.
    ///
    /// Opt-in via MAPX_EROSION_TRACE:
    ///   hash            per-iteration FNV-1a of the state arrays (512 lines, ~60 KB)
    ///   dump=N[,M-P]    the whole height/water/flux arrays for those iterations (res^2 * 4 each)
    ///
    /// The loop schedules 512 iterations of jobs without completing any of them, so a checkpoint
    /// Complete()s the chain mid-loop: earlier execution, same arithmetic (one linear chain).
    ///
    /// <b>27148878 restructured the loop</b> (research/2026-12-08-port-27148878/erosion.md §1, §4):
    /// water fill and evaporation fold into the flux/erosion jobs, the angle map is gone (inlined
    /// into ErosionAndDepositionJob), flux is four float arrays, and height and sediment are
    /// double-buffered with swaps at the end of the body. So:
    /// - The checkpoint sits after the swaps, where the height/sediment locals hold the
    ///   iteration's output; the handle is the one TransportSedimentJob (last schedule) returns.
    /// - Flux is hashed and dumped re-interleaved as the old [L,R,T,B] float4 layout
    ///   (Left = x, Right = y, Top = z, Bottom = w), so it stays comparable with old hashes.
    /// - The angle column of iterations.txt is a literal `-`: there is no array to hash. A reader
    ///   that requires six hex hashes per line must accept it (oracle/verify.rs::iterations).
    ///   No angle dump is written.
    /// </summary>
    internal static class ErosionTrace
    {
        private static bool _hash;
        private static HashSet<int> _dump;
        private static int _iteration;
        private static readonly List<string> Hashes = new List<string>();

        internal static bool Enabled => _hash || _dump != null;

        internal static void Init()
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_EROSION_TRACE");
            if (string.IsNullOrEmpty(spec)) return;

            foreach (var part in spec.Split(','))
            {
                var token = part.Trim();
                if (token.Length == 0) continue;
                if (token == "hash") { _hash = true; continue; }
                if (token.StartsWith("dump=", StringComparison.Ordinal)) token = token.Substring(5);
                AddRange(token);
            }

            Trace.Log("erosion trace: hash=" + _hash + " dumps=" + (_dump == null ? 0 : _dump.Count));
        }

        private static void AddRange(string token)
        {
            _dump = _dump ?? new HashSet<int>();
            var dash = token.IndexOf('-');
            if (dash > 0)
            {
                if (int.TryParse(token.Substring(0, dash), out var from) &&
                    int.TryParse(token.Substring(dash + 1), out var to))
                    for (var i = from; i <= to; i++) _dump.Add(i);
                return;
            }
            if (int.TryParse(token, out var single)) _dump.Add(single);
        }

        internal static void Patch(Harmony harmony)
        {
            Init();
            if (!Enabled) return;

            var target = AccessTools.Method(typeof(GenerateErosion), "GridErosion");
            if (target == null) { Trace.Warn("erosion trace: GenerateErosion.GridErosion not found — NO erosion/iterations.txt"); return; }

            try
            {
                harmony.Patch(target,
                    transpiler: new HarmonyMethod(AccessTools.Method(typeof(ErosionTrace), nameof(Transpiler))),
                    postfix: new HarmonyMethod(AccessTools.Method(typeof(ErosionTrace), nameof(Finish))));
            }
            catch (Exception ex)
            {
                Trace.Warn("erosion trace: cannot patch GridErosion — " + ex.Message);
            }
        }

        /// <summary>
        /// Injects <see cref="Checkpoint"/> after the last buffer-swap store of each iteration: the
        /// last store, before the loop's back-edge, into any of the four double-buffered locals
        /// (both heights, both sediments) following the TransportSedimentJob schedule.
        /// </summary>
        private static IEnumerable<CodeInstruction> Transpiler(IEnumerable<CodeInstruction> instructions)
        {
            var code = new List<CodeInstruction>(instructions);

            // In Checkpoint's argument order.
            var loads = new[]
            {
                LoadStoredInto(code, "PrepareMapJob", "HeightMapAsFloat", false),
                LoadStoredInto(code, "RefillOceanJob", "WaterMap", false),
                LoadStoredInto(code, "ErosionAndDepositionJob", "SedimentMap", false),
                LoadStoredInto(code, "AdjustWaterHeightByFluxJob", "VelocityMap", false),
                LoadStoredInto(code, "CalculateOutputFluxJob", "FluxLeft", false),
                LoadStoredInto(code, "CalculateOutputFluxJob", "FluxRight", false),
                LoadStoredInto(code, "CalculateOutputFluxJob", "FluxTop", false),
                LoadStoredInto(code, "CalculateOutputFluxJob", "FluxBottom", false),
            };
            var swapped = new HashSet<int>
            {
                LocalIndex(loads[0] ?? new CodeInstruction(OpCodes.Nop)),
                LocalIndex(loads[2] ?? new CodeInstruction(OpCodes.Nop)),
                LocalIndex(LoadStoredInto(code, "ErosionAndDepositionJob", "TerrainHeightMapDstFloat", false) ?? new CodeInstruction(OpCodes.Nop)),
                LocalIndex(LoadStoredInto(code, "TransportSedimentJob", "SedimentMap", false) ?? new CodeInstruction(OpCodes.Nop)),
            };
            var transport = ScheduleOf(code, "TransportSedimentJob");
            var handleStore = transport < 0 ? -1 : NextStore(code, transport, 4);
            var backEdge = handleStore < 0 ? -1 : NextBackEdge(code, handleStore);
            var lastSwap = -1;
            for (var i = handleStore + 1; handleStore >= 0 && i < backEdge; i++)
                if (IsStore(code[i]) && swapped.Contains(LocalIndex(code[i]))) lastSwap = i;

            if (Array.IndexOf(loads, null) >= 0 || swapped.Contains(-1) || swapped.Count != 4 || lastSwap < 0)
            {
                Trace.Warn("erosion trace: anchors not found (missing load " + Array.IndexOf(loads, null) +
                           ", swap locals " + swapped.Count + (swapped.Contains(-1) ? " incl. unresolved" : "") +
                           ", transport schedule " + transport + ", handle store " + handleStore + ", back-edge " + backEdge +
                           ", last swap " + lastSwap + ") — running unpatched, NO erosion/iterations.txt");
                return code;
            }

            var injected = new List<CodeInstruction> { LoadOf(code[handleStore]) };
            injected.AddRange(loads);
            injected.Add(new CodeInstruction(OpCodes.Call, AccessTools.Method(typeof(ErosionTrace), nameof(Checkpoint))));
            code.InsertRange(lastSwap + 1, injected);

            Trace.Log("erosion trace: checkpoint injected after the buffer swaps (handle local " +
                      LocalIndex(code[handleStore]) + ")");
            return code;
        }

        private static int NextStore(List<CodeInstruction> code, int from, int within)
        {
            for (var i = from + 1; i < code.Count && i <= from + within; i++)
                if (IsStore(code[i])) return i;
            return -1;
        }

        /// <summary>The `blt` closing the 512-iteration for loop: the first conditional branch after `from`.</summary>
        private static int NextBackEdge(List<CodeInstruction> code, int from)
        {
            for (var i = from + 1; i < code.Count; i++)
                if (code[i].opcode == OpCodes.Blt || code[i].opcode == OpCodes.Blt_S) return i;
            return -1;
        }

        /// <summary>
        /// Called at the end of every loop iteration. Completing the handle here is what makes the
        /// arrays safe to read — without it the jobs have only been scheduled.
        /// </summary>
        internal static void Checkpoint(
            JobHandle dependsOn,
            NativeArray<float> height,
            NativeArray<float> water,
            NativeArray<float> sediment,
            NativeArray<float2> velocity,
            NativeArray<float> fluxLeft,
            NativeArray<float> fluxRight,
            NativeArray<float> fluxTop,
            NativeArray<float> fluxBottom)
        {
            var iteration = _iteration++;
            try
            {
                dependsOn.Complete();
                var flux = new[] { fluxLeft, fluxRight, fluxTop, fluxBottom };

                if (_hash)
                    Hashes.Add(string.Join(" ", new[]
                    {
                        iteration.ToString(),
                        Fnv1a(height).ToString("x16"),
                        Fnv1a(water).ToString("x16"),
                        Fnv1a(sediment).ToString("x16"),
                        Fnv1a(velocity.Reinterpret<float>(8)).ToString("x16"),
                        Fnv1aInterleaved(flux).ToString("x16"),
                        "-",
                    }));

                if (_dump != null && _dump.Contains(iteration))
                {
                    var suffix = "-" + iteration.ToString("D3") + ".bin";
                    Trace.WriteBytes("erosion/height" + suffix, ToBytes(new[] { height }));
                    Trace.WriteBytes("erosion/water" + suffix, ToBytes(new[] { water }));
                    Trace.WriteBytes("erosion/flux" + suffix, ToBytes(flux));
                }
            }
            catch (Exception ex)
            {
                Trace.Warn("erosion checkpoint " + iteration + " failed — " + ex.Message);
            }
        }

        private static void Finish()
        {
            if (!Enabled) return;
            try
            {
                if (Hashes.Count == 0 && _iteration == 0)
                {
                    Trace.Warn("erosion trace: GridErosion ran but no checkpoint fired — NO erosion/iterations.txt");
                    return;
                }
                Trace.WriteBytes("erosion/iterations.txt",
                    System.Text.Encoding.UTF8.GetBytes(string.Join("\n", Hashes.ToArray()) + "\n"));
                Trace.Log("erosion trace: " + Hashes.Count + " iterations hashed");
            }
            catch (Exception ex)
            {
                Trace.Warn("erosion trace write failed — " + ex.Message);
            }
        }

        /// <summary>
        /// FNV-1a over raw bits, a 32-bit word at a time: two arrays hash alike only if every bit
        /// agrees. math.asuint avoids allocating per float.
        /// </summary>
        private static ulong Fnv1a(NativeArray<float> values) => Fnv1aInterleaved(new[] { values });

        /// <summary>Hashes `arrays` as if interleaved cell by cell: [a0[0], a1[0], …, a0[1], …].</summary>
        private static ulong Fnv1aInterleaved(NativeArray<float>[] arrays)
        {
            var hash = 14695981039346656037UL;
            for (var i = 0; i < arrays[0].Length; i++)
            {
                foreach (var array in arrays)
                {
                    hash ^= math.asuint(array[i]);
                    hash *= 1099511628211UL;
                }
            }
            return hash;
        }

        private static byte[] ToBytes(NativeArray<float>[] arrays)
        {
            var width = arrays.Length;
            var bytes = new byte[arrays[0].Length * 4 * width];
            for (var i = 0; i < arrays[0].Length; i++)
                for (var a = 0; a < width; a++)
                    Buffer.BlockCopy(BitConverter.GetBytes(arrays[a][i]), 0, bytes, (i * width + a) * 4, 4);
            return bytes;
        }
    }
}
