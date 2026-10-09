using System;
using System.Collections.Generic;
using System.Reflection;
using System.Reflection.Emit;
using HarmonyLib;
using Unity.Collections;
using Unity.Jobs;
using Unity.Mathematics;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Per-iteration ground truth for GenerateErosion's 512-iteration loop.
    ///
    /// A stage-level snapshot only says "the port's output is wrong"; this says which iteration it
    /// first went wrong in, which turns an FMA/rounding hunt from guesswork into a lookup. See
    /// PORT-SPEC §8.
    ///
    /// Opt-in via MAPX_EROSION_TRACE:
    ///   hash            per-iteration FNV-1a of all six state arrays (512 lines, ~60 KB)
    ///   dump=N[,M-P]    the whole height/water/angle arrays for those iterations (res^2 * 4 each)
    ///
    /// The loop schedules 512 iterations of jobs without completing any of them, so a checkpoint
    /// has to Complete() the chain mid-loop. That forces execution earlier than the game would but
    /// changes no arithmetic: the handles form one linear dependency chain.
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
            if (target == null) { Trace.Warn("erosion trace: GenerateErosion.GridErosion not found"); return; }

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
        /// Injects <see cref="Checkpoint"/> at the end of each loop iteration.
        ///
        /// Both anchors are semantic rather than positional, so the patch survives the stage being
        /// recompiled: the height array is whichever local is stored into
        /// PrepareMapJob.HeightMapAsFloat, and the end of an iteration is the dependsOn store that
        /// follows the last job scheduled in the loop body (EvaporationJob).
        /// </summary>
        private static IEnumerable<CodeInstruction> Transpiler(IEnumerable<CodeInstruction> instructions)
        {
            var code = new List<CodeInstruction>(instructions);

            // Every state array the loop carries, in the order Checkpoint takes them. Hashing all
            // six is what lets a divergence name the pass that caused it: height alone cannot
            // distinguish "the flux was already wrong" from "erosion applied it wrong".
            var loads = new[]
            {
                LoadOfLocalStoredInto(code, "PrepareMapJob", "HeightMapAsFloat"),
                LoadOfLocalStoredInto(code, "RefillOceanJob", "WaterMap"),
                LoadOfLocalStoredInto(code, "ErosionAndDepositionJob", "SedimentMap"),
                LoadOfLocalStoredInto(code, "AdjustWaterHeightByFluxJob", "VelocityMap"),
                LoadOfLocalStoredInto(code, "CalculateOutputFluxJob", "FluxMap"),
                LoadOfLocalStoredInto(code, "TileCalculateAngleMap", "AngleMap"),
            };
            var anchor = ScheduleOf(code, "EvaporationJob");
            if (Array.IndexOf(loads, null) >= 0 || anchor < 0)
            {
                Trace.Warn("erosion trace: anchors not found (missing load " +
                           Array.IndexOf(loads, null) + ", evaporation schedule " + anchor +
                           ") — running unpatched");
                return code;
            }

            // The dependsOn store right after the schedule call; the checkpoint needs that handle.
            var store = -1;
            for (var i = anchor; i < code.Count && i < anchor + 4; i++)
                if (code[i].opcode == OpCodes.Stloc || code[i].opcode == OpCodes.Stloc_S ||
                    code[i].opcode.Name.StartsWith("stloc.", StringComparison.Ordinal)) { store = i; break; }

            if (store < 0)
            {
                Trace.Warn("erosion trace: no dependsOn store after EvaporationJob — running unpatched");
                return code;
            }

            var handleLocal = LocalIndex(code[store]);
            var handleLoad = LoadOfLocal(code, handleLocal);
            if (handleLoad == null)
            {
                Trace.Warn("erosion trace: no load of the dependsOn local — running unpatched");
                return code;
            }

            // Existing load instructions are cloned rather than synthesised: it keeps whatever
            // short/long ldloc form the method already uses, which the emitter is guaranteed to
            // accept.
            var injected = new List<CodeInstruction> { handleLoad };
            injected.AddRange(loads);
            injected.Add(new CodeInstruction(OpCodes.Call,
                AccessTools.Method(typeof(ErosionTrace), nameof(Checkpoint))));
            code.InsertRange(store + 1, injected);

            Trace.Log("erosion trace: checkpoint injected after local " + handleLocal);
            return code;
        }

        /// <summary>A clone of the ldloc feeding a stfld of the named job field.</summary>
        private static CodeInstruction LoadOfLocalStoredInto(List<CodeInstruction> code, string jobType, string field)
        {
            for (var i = 1; i < code.Count; i++)
            {
                if (code[i].opcode != OpCodes.Stfld) continue;
                var target = code[i].operand as FieldInfo;
                if (target == null || target.Name != field) continue;
                if (target.DeclaringType == null || target.DeclaringType.Name != jobType) continue;
                if (LocalIndex(code[i - 1]) >= 0) return CloneLoad(code[i - 1]);
            }
            return null;
        }

        private static CodeInstruction LoadOfLocal(List<CodeInstruction> code, int local)
        {
            if (local < 0) return null;
            foreach (var instruction in code)
            {
                var name = instruction.opcode.Name ?? "";
                if (!name.StartsWith("ldloc", StringComparison.Ordinal)) continue;
                if (name.StartsWith("ldloca", StringComparison.Ordinal)) continue;
                if (LocalIndex(instruction) == local) return CloneLoad(instruction);
            }
            return null;
        }

        private static CodeInstruction CloneLoad(CodeInstruction load) =>
            new CodeInstruction(load.opcode, load.operand);

        /// <summary>Index of the Schedule/ScheduleByRef call generic over the named job type.</summary>
        private static int ScheduleOf(List<CodeInstruction> code, string jobType)
        {
            for (var i = 0; i < code.Count; i++)
            {
                var method = code[i].operand as MethodInfo;
                if (method == null || !method.IsGenericMethod) continue;
                if (!method.Name.StartsWith("Schedule", StringComparison.Ordinal)) continue;
                foreach (var argument in method.GetGenericArguments())
                    if (argument.Name == jobType) return i;
            }
            return -1;
        }

        private static int LocalIndex(CodeInstruction instruction)
        {
            var name = instruction.opcode.Name ?? "";
            if (name.StartsWith("ldloc.", StringComparison.Ordinal) ||
                name.StartsWith("stloc.", StringComparison.Ordinal))
            {
                var suffix = name.Substring(6);
                if (int.TryParse(suffix, out var inline)) return inline;
            }
            if (instruction.operand is LocalBuilder builder) return builder.LocalIndex;
            if (instruction.operand is int index) return index;
            if (instruction.operand is byte small) return small;
            return -1;
        }

        /// <summary>
        /// Called at the end of every loop iteration. Completing the handle here is what makes the
        /// height array safe to read — without it the jobs have only been scheduled.
        /// </summary>
        internal static void Checkpoint(
            JobHandle dependsOn,
            NativeArray<float> height,
            NativeArray<float> water,
            NativeArray<float> sediment,
            NativeArray<float2> velocity,
            NativeArray<float4> flux,
            NativeArray<float> angle)
        {
            var iteration = _iteration++;
            try
            {
                // Completing a copy still completes the underlying jobs.
                dependsOn.Complete();

                if (_hash)
                    Hashes.Add(string.Join(" ", new[]
                    {
                        iteration.ToString(),
                        Fnv1a(height).ToString("x16"),
                        Fnv1a(water).ToString("x16"),
                        Fnv1a(sediment).ToString("x16"),
                        Fnv1a(velocity.Reinterpret<float>(8)).ToString("x16"),
                        Fnv1a(flux.Reinterpret<float>(16)).ToString("x16"),
                        Fnv1a(angle).ToString("x16"),
                    }));

                if (_dump != null && _dump.Contains(iteration))
                {
                    var suffix = "-" + iteration.ToString("D3") + ".bin";
                    Trace.WriteBytes("erosion/height" + suffix, ToBytes(height));
                    Trace.WriteBytes("erosion/water" + suffix, ToBytes(water));
                    Trace.WriteBytes("erosion/angle" + suffix, ToBytes(angle));
                    Trace.WriteBytes("erosion/flux" + suffix, ToBytes(flux.Reinterpret<float>(16)));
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
        /// agrees. Word-at-a-time rather than byte-at-a-time because this runs 512 times over the
        /// whole map — per-byte costs minutes at size 4500, and both sides mix identically either
        /// way. math.asuint avoids allocating per float.
        /// </summary>
        private static ulong Fnv1a(NativeArray<float> values)
        {
            var hash = 14695981039346656037UL;
            for (var i = 0; i < values.Length; i++)
            {
                hash ^= math.asuint(values[i]);
                hash *= 1099511628211UL;
            }
            return hash;
        }

        private static byte[] ToBytes(NativeArray<float> values)
        {
            var bytes = new byte[values.Length * 4];
            for (var i = 0; i < values.Length; i++)
                Buffer.BlockCopy(BitConverter.GetBytes(values[i]), 0, bytes, i * 4, 4);
            return bytes;
        }
    }
}
