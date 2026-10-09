using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Reflection.Emit;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The per-candidate score stream inside PlaceMonuments.Process.
    ///
    /// 81 final placements are one scalar per stage: they say the port is wrong, never whether
    /// GetDistanceInfo, OBB.SqrDistance, Mathf.RoundToInt or the gate ordering made it wrong. Every
    /// candidate that survives the distance gate emits one record here, so a port diffs its own
    /// replay candidate by candidate — the same move that turned the RNG draw stream into an oracle
    /// for five ported pieces at once. See PLACEMENT-SPEC §1 for the locals this names.
    ///
    /// MAPX_MONUMENT_SCORE=&lt;count&gt; records up to that many candidates per PlaceMonuments stage
    /// whose ResourceFolder is listed in MAPX_MONUMENT_FOLDER — the same scoping the draw stream
    /// uses, so both cover the same set — and writes monument-scores-&lt;order&gt;.bin: eighteen
    /// little-endian 4-byte fields per record, in order
    ///   u32 prefabId, i32 k, f32 posX, f32 posY, f32 posZ,
    ///   f32 rotX, f32 rotY, f32 rotZ, f32 rotW, f32 scaleX, f32 scaleY, f32 scaleZ,
    ///   f32 minDistanceSameType, f32 minDistanceDifferentType, f32 minDistanceDungeonEntrance,
    ///   i32 score, i32 bestBefore, i32 accepted.
    /// prefabId and k (the 0..9999 candidate index) are the join key against a port's own replay;
    /// pos/rot/scale are the candidate after ApplyDecorComponents, before the dungeon-entrance snap
    /// moves it.
    ///
    /// rot and scale are here because they are the only inputs to the distances below that nothing
    /// else observes. The draw stream proves ApplyDecorComponents consumed the right randomness, not
    /// that it turned it into the right quaternion, and the world dump only records the candidates
    /// that were accepted. A one-ulp rotation on a rejected candidate is otherwise invisible until
    /// it shows up as an unattributable one-ulp distance.
    /// </summary>
    internal static class MonumentScoreTrace
    {
        private const int RecordBytes = 72;

        private static int _limit;
        private static StageScope _scope;
        private static int _count;
        private static int _acceptedOffset = -1;
        private static MemoryStream _buffer;
        private static BinaryWriter _writer;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_MONUMENT_SCORE");
            if (string.IsNullOrEmpty(spec) || !int.TryParse(spec.Trim(), out _limit) || _limit <= 0)
                return;

            _scope = new StageScope(Environment.GetEnvironmentVariable("MAPX_MONUMENT_FOLDER"),
                "monument/military_bases");

            // The candidate loop moved out of Process and into TryFindSpawn in the protocol-287
            // build, alongside RelaxationTiers/PlacementRungs/PlaceRemainingMonuments. Transpiling
            // Process there finds no anchor at all and runs unpatched, which is how
            // 287-ue-1337-4500 came out with four full draw streams and four ZERO-length score
            // streams. Whichever method carries the loop is the target; both are tried.
            var target = AccessTools.Method(typeof(PlaceMonuments), "TryFindSpawn")
                         ?? AccessTools.Method(typeof(PlaceMonuments), "Process", new[] { typeof(uint) });
            if (target == null) { Trace.Warn("monument score: neither PlaceMonuments.TryFindSpawn nor .Process(uint) found"); return; }
            Trace.Log("monument score: target is PlaceMonuments." + target.Name);

            // NOT `_limit * RecordBytes`: that overflows int above a limit of ~29.8M and throws
            // "Capacity must be positive", which the isolated patch loop catches — so a large
            // -MonumentLimit silently produced full draw streams and NO score streams, and the audit
            // blamed the env vars. MemoryStream grows on demand, so pre-sizing buys little; cap it.
            const int maxPrealloc = 64 * 1024 * 1024;
            _buffer = new MemoryStream(_limit < maxPrealloc / RecordBytes ? _limit * RecordBytes : maxPrealloc);
            _writer = new BinaryWriter(_buffer);
            harmony.Patch(target,
                transpiler: new HarmonyMethod(AccessTools.Method(typeof(MonumentScoreTrace), nameof(Transpiler))));
            Trace.Log("monument score: up to " + _limit + " candidates per stage during " + _scope.Describe());
        }

        internal static void StageStarted(string stage, object component, int order)
        {
            if (_writer == null || !_scope.Enter(stage, component, order)) return;
            _buffer.SetLength(0);
            _count = 0;
            _acceptedOffset = -1;
        }

        internal static void StageFinished(string stage)
        {
            if (_writer == null || !_scope.Leave(stage, out var order)) return;
            _acceptedOffset = -1;
            Trace.WriteBytes(StageScope.FileName("monument-scores", order), _buffer.ToArray());
            Trace.Log("monument score: wrote " + _count + " candidates for order " + order);
        }

        /// <summary>
        /// Injects <see cref="Score"/> before the `num9 &lt;= num7` gate and <see cref="Accepted"/>
        /// after the `num7 = num9` store that admits a candidate.
        ///
        /// Every anchor is semantic, so the patch survives the stage being recompiled: the score
        /// local is whichever int a Mathf.RoundToInt result is added to or subtracted from, the gate
        /// is the `ble` that compares it against another int, the running best is that comparison's
        /// right operand, the candidate index is what the 10 000-attempt loop condition compares, and
        /// pos/prefab are whichever locals become SpawnInfo.position/.prefab.
        /// </summary>
        private static IEnumerable<CodeInstruction> Transpiler(IEnumerable<CodeInstruction> instructions)
        {
            var code = new List<CodeInstruction>(instructions);

            var getDistanceInfo = AccessTools.Method(typeof(PlaceMonuments), "GetDistanceInfo");
            var distCall = getDistanceInfo == null ? -1 : IndexOfCall(code, getDistanceInfo);
            var scoreStore = ScoreStore(code);
            var posLoad = LoadOfLocalStoredInto(code, "SpawnInfo", "position");
            var rotLoad = LoadOfLocalStoredInto(code, "SpawnInfo", "rotation");
            var scaleLoad = LoadOfLocalStoredInto(code, "SpawnInfo", "scale");
            var prefabLoad = LoadOfLocalStoredInto(code, "SpawnInfo", "prefab");
            if (distCall < 0 || distCall + 1 >= code.Count || scoreStore < 0 || posLoad == null ||
                rotLoad == null || scaleLoad == null || prefabLoad == null)
            {
                Trace.Warn("monument score: anchors not found (GetDistanceInfo " + distCall +
                           ", score store " + scoreStore + ", pos " + (posLoad != null) +
                           ", rot " + (rotLoad != null) + ", scale " + (scaleLoad != null) +
                           ", prefab " + (prefabLoad != null) + ") — running unpatched");
                return code;
            }

            var distLoad = LoadOf(code[distCall + 1]);
            var scoreLoad = LoadOf(code[scoreStore]);
            var scoreLocal = LocalIndex(code[scoreStore]);
            var gate = Gate(code, scoreLocal);
            if (distLoad == null || scoreLoad == null || gate < 0)
            {
                Trace.Warn("monument score: no distanceInfo/score load or no score gate — running unpatched");
                return code;
            }

            var bestLoad = LoadOf(code[gate - 1]);
            var bestLocal = LocalIndex(code[gate - 1]);
            var accept = Accept(code, scoreLocal, bestLocal);
            if (bestLoad == null || accept < 0)
            {
                Trace.Warn("monument score: no running-best local or no accept store — running unpatched");
                return code;
            }

            var fields = new[] { "minDistanceSameType", "minDistanceDifferentType", "minDistanceDungeonEntrance" };
            var distFields = new FieldInfo[fields.Length];
            for (var i = 0; i < fields.Length; i++) distFields[i] = AccessTools.Field(getDistanceInfo.ReturnType, fields[i]);
            if (Array.IndexOf(distFields, null) >= 0)
            {
                Trace.Warn("monument score: DistanceInfo field " + Array.IndexOf(distFields, null) +
                           " missing — running unpatched");
                return code;
            }

            var injected = new List<CodeInstruction>
            {
                Clone(prefabLoad), CandidateIndex(code), Clone(posLoad), Clone(rotLoad), Clone(scaleLoad),
            };
            foreach (var field in distFields)
            {
                injected.Add(Clone(distLoad));
                injected.Add(new CodeInstruction(OpCodes.Ldfld, field));
            }
            injected.Add(Clone(scoreLoad));
            injected.Add(Clone(bestLoad));
            injected.Add(new CodeInstruction(OpCodes.Call, AccessTools.Method(typeof(MonumentScoreTrace), nameof(Score))));

            // Both calls go *after* the score local's load, so they leave that int on the stack and
            // no branch target moves — which is what makes label rewriting unnecessary here.
            // Descending, so the earlier insertion does not shift the later index.
            code.Insert(accept, new CodeInstruction(OpCodes.Call, AccessTools.Method(typeof(MonumentScoreTrace), nameof(Accepted))));
            code.InsertRange(gate - 1, injected);

            Trace.Log("monument score: gate at score local " + scoreLocal + ", best local " + bestLocal);
            return code;
        }

        /// <summary>
        /// The store that accumulates a candidate's score, which names the score local.
        ///
        /// Two spellings, because the stage has compiled to both. Inline —
        /// `num9 -= Mathf.RoundToInt(...)` — while the loop lived in Process; and hoisted —
        /// `int num6 = Mathf.RoundToInt(...); … num4 -= num6` — in TryFindSpawn, where the Min/Max
        /// branch uses the rounded value twice so Roslyn gives it a local of its own and the
        /// RoundToInt call is no longer adjacent to the accumulate.
        ///
        /// The looser second rule is kept honest by requiring the local it names to also have a
        /// `ble` gate against another local: that is the `num4 &lt;= num2` reject, and no other
        /// self-accumulating int in the method has one.
        /// </summary>
        private static int ScoreStore(List<CodeInstruction> code)
        {
            for (var i = 0; i + 2 < code.Count; i++)
            {
                if (!(code[i].operand is MethodInfo method)) continue;
                if (method.Name != "RoundToInt" || method.DeclaringType != typeof(Mathf)) continue;
                if (code[i + 1].opcode != OpCodes.Sub && code[i + 1].opcode != OpCodes.Add) continue;
                if (IsStore(code[i + 2]) && LocalIndex(code[i + 2]) >= 0 &&
                    Gate(code, LocalIndex(code[i + 2])) >= 0) return i + 2;
            }
            // `ldloc X; ldloc Y; add|sub; stloc X`.
            for (var i = 3; i < code.Count; i++)
            {
                if (!IsStore(code[i])) continue;
                var local = LocalIndex(code[i]);
                if (local < 0) continue;
                if (code[i - 1].opcode != OpCodes.Sub && code[i - 1].opcode != OpCodes.Add) continue;
                if (!IsLoad(code[i - 3]) || LocalIndex(code[i - 3]) != local) continue;
                if (Gate(code, local) >= 0) return i;
            }
            return -1;
        }

        /// <summary>The `num9 &lt;= num7` branch: a ble whose left operand is the score local.</summary>
        private static int Gate(List<CodeInstruction> code, int scoreLocal)
        {
            for (var i = 2; i < code.Count; i++)
            {
                if (code[i].opcode != OpCodes.Ble && code[i].opcode != OpCodes.Ble_S) continue;
                if (!IsLoad(code[i - 2]) || LocalIndex(code[i - 2]) != scoreLocal) continue;
                if (IsLoad(code[i - 1]) && LocalIndex(code[i - 1]) >= 0) return i;
            }
            return -1;
        }

        /// <summary>The `num7 = num9` store in the accept block.</summary>
        private static int Accept(List<CodeInstruction> code, int scoreLocal, int bestLocal)
        {
            for (var i = 1; i + 1 < code.Count; i++)
            {
                if (!IsStore(code[i]) || LocalIndex(code[i]) != bestLocal) continue;
                if (IsLoad(code[i - 1]) && LocalIndex(code[i - 1]) == scoreLocal) return i;
            }
            return -1;
        }

        /// <summary>
        /// The candidate counter is whatever the attempt loop's condition compares. Two spellings:
        /// the literal `i &lt; 10000` the loop had while it lived in Process, and `i &lt; attempts`
        /// now that TryFindSpawn takes the bound as a parameter. Best effort: a missing k costs one
        /// join column, not the capture.
        /// </summary>
        private static CodeInstruction CandidateIndex(List<CodeInstruction> code)
        {
            for (var i = 1; i + 1 < code.Count; i++)
            {
                if (code[i + 1].opcode != OpCodes.Blt && code[i + 1].opcode != OpCodes.Blt_S) continue;
                var literal = code[i].opcode == OpCodes.Ldc_I4 && code[i].operand is int bound && bound == 10000;
                if (!literal && !IsArgLoad(code[i])) continue;
                if (IsLoad(code[i - 1]) && LocalIndex(code[i - 1]) >= 0) return Clone(code[i - 1]);
            }
            return new CodeInstruction(OpCodes.Ldc_I4_M1);
        }

        /// <summary>
        /// A clone of the load feeding a stfld of the named field.
        ///
        /// Arguments count, not just locals: `spawnInfo.prefab = prefab` reads a *parameter* in
        /// TryFindSpawn where it read a local in Process, and requiring a local here is what made
        /// the whole transpiler bail with "prefab False" on the protocol-287 build. The result is
        /// only ever cloned onto the stack, so it needs no slot index.
        /// </summary>
        private static CodeInstruction LoadOfLocalStoredInto(List<CodeInstruction> code, string ownerType, string field)
        {
            for (var i = 1; i < code.Count; i++)
            {
                if (code[i].opcode != OpCodes.Stfld) continue;
                if (!(code[i].operand is FieldInfo target) || target.Name != field) continue;
                if (target.DeclaringType == null || target.DeclaringType.Name != ownerType) continue;
                if (IsLoad(code[i - 1]) && LocalIndex(code[i - 1]) >= 0) return Clone(code[i - 1]);
                if (IsArgLoad(code[i - 1])) return Clone(code[i - 1]);
            }
            return null;
        }

        /// <summary>`ldarg`/`ldarg.N`/`ldarg.s`, but never `ldarga` — that pushes an address.</summary>
        private static bool IsArgLoad(CodeInstruction instruction)
        {
            var name = instruction.opcode.Name ?? "";
            return name.StartsWith("ldarg", StringComparison.Ordinal) &&
                   !name.StartsWith("ldarga", StringComparison.Ordinal);
        }

        /// <summary>The ldloc matching a stloc, in whatever short/long form the store used.</summary>
        private static CodeInstruction LoadOf(CodeInstruction store)
        {
            if (store.opcode == OpCodes.Stloc_0) return new CodeInstruction(OpCodes.Ldloc_0);
            if (store.opcode == OpCodes.Stloc_1) return new CodeInstruction(OpCodes.Ldloc_1);
            if (store.opcode == OpCodes.Stloc_2) return new CodeInstruction(OpCodes.Ldloc_2);
            if (store.opcode == OpCodes.Stloc_3) return new CodeInstruction(OpCodes.Ldloc_3);
            if (store.opcode == OpCodes.Stloc_S) return new CodeInstruction(OpCodes.Ldloc_S, store.operand);
            if (store.opcode == OpCodes.Stloc) return new CodeInstruction(OpCodes.Ldloc, store.operand);
            return IsLoad(store) ? Clone(store) : null;
        }

        private static CodeInstruction Clone(CodeInstruction instruction) =>
            new CodeInstruction(instruction.opcode, instruction.operand);

        private static int IndexOfCall(List<CodeInstruction> code, MethodInfo method)
        {
            for (var i = 0; i < code.Count; i++)
                if (code[i].operand is MethodInfo called &&
                    called.Name == method.Name && called.DeclaringType == method.DeclaringType) return i;
            return -1;
        }

        private static bool IsLoad(CodeInstruction instruction)
        {
            var name = instruction.opcode.Name ?? "";
            return name.StartsWith("ldloc", StringComparison.Ordinal) &&
                   !name.StartsWith("ldloca", StringComparison.Ordinal);
        }

        private static bool IsStore(CodeInstruction instruction) =>
            (instruction.opcode.Name ?? "").StartsWith("stloc", StringComparison.Ordinal);

        private static int LocalIndex(CodeInstruction instruction)
        {
            var name = instruction.opcode.Name ?? "";
            if (name.StartsWith("ldloc.", StringComparison.Ordinal) ||
                name.StartsWith("stloc.", StringComparison.Ordinal))
            {
                if (int.TryParse(name.Substring(6), out var inline)) return inline;
            }
            if (instruction.operand is LocalBuilder builder) return builder.LocalIndex;
            if (instruction.operand is int index) return index;
            if (instruction.operand is byte small) return small;
            return -1;
        }

        internal static void Score(object prefab, int k, Vector3 pos, Quaternion rot, Vector3 scale,
            float minSameType, float minDifferentType, float minDungeonEntrance, int score, int bestBefore)
        {
            _acceptedOffset = -1;
            if (!_scope.Active || _count >= _limit) return;
            _count++;

            _writer.Write((prefab as Prefab)?.ID ?? 0u);
            _writer.Write(k);
            _writer.Write(pos.x);
            _writer.Write(pos.y);
            _writer.Write(pos.z);
            _writer.Write(rot.x);
            _writer.Write(rot.y);
            _writer.Write(rot.z);
            _writer.Write(rot.w);
            _writer.Write(scale.x);
            _writer.Write(scale.y);
            _writer.Write(scale.z);
            _writer.Write(minSameType);
            _writer.Write(minDifferentType);
            _writer.Write(minDungeonEntrance);
            _writer.Write(score);
            _writer.Write(bestBefore);
            _writer.Write(0);
            _acceptedOffset = (int)_buffer.Position - 4;
        }

        /// Patches the flag in place rather than buffering the record: acceptance is only known
        /// several gates later, and no other candidate is written in between.
        internal static void Accepted()
        {
            if (_acceptedOffset < 0) return;
            _buffer.GetBuffer()[_acceptedOffset] = 1;
            _acceptedOffset = -1;
        }
    }
}
