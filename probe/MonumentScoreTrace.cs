using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Reflection.Emit;
using HarmonyLib;
using UnityEngine;
using static MapExplorer.WorldProbe.ILAnchors;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The per-candidate score stream inside PlaceMonuments.TryFindSpawn.
    ///
    /// 81 final placements are one scalar per stage: they say the port is wrong, never whether the
    /// distances, OBB.SqrDistance, Mathf.RoundToInt or the gate ordering made it wrong. This emits
    /// one record per candidate so a port diffs its own replay candidate by candidate. See
    /// PLACEMENT-SPEC §1.
    ///
    /// MAPX_MONUMENT_SCORE=&lt;count&gt; records up to that many candidates per PlaceMonuments stage
    /// whose ResourceFolder is listed in MAPX_MONUMENT_FOLDER (the draw stream's scoping) and writes
    /// two parallel files, record i of one describing the same candidate as record i of the other.
    ///
    /// monument-scores-&lt;order&gt;.bin, unchanged since 25675327: eighteen little-endian 4-byte
    /// fields per record,
    ///   u32 prefabId, i32 k, f32 posX, f32 posY, f32 posZ,
    ///   f32 rotX, f32 rotY, f32 rotZ, f32 rotW, f32 scaleX, f32 scaleY, f32 scaleZ,
    ///   f32 minDistanceSameType, f32 minDistanceDifferentType, f32 minDistanceDungeonEntrance,
    ///   i32 score, i32 bestBefore, i32 accepted.
    /// prefabId and k (the candidate index) are the join key; pos/rot/scale are the candidate after
    /// ApplyDecorComponents, before anchors and the dungeon-entrance snap. rot and scale are the
    /// only inputs to the distances that nothing else observes.
    ///
    /// monument-score-gates-&lt;order&gt;.bin, new on 27148878: two i32 per record,
    ///   i32 status (0 tier-rejected, never scored by the game; 1 TryGetDistanceScore false;
    ///               2 TryGetDistanceScore true), i32 gameScore (its `out score`; 0 for status 0).
    ///
    /// <b>27148878 moved the distance work out of TryFindSpawn</b> (GetDistanceInfo is gone; see
    /// research/2026-12-08-port-27148878/monuments-dungeon.md §1). The new chain runs
    /// CheckTierPlacement BEFORE scoring, and TryGetDistanceScore exits early with a partial score
    /// once it cannot beat the best. To keep the main file's meaning, its fields are what the old
    /// GetDistanceInfo + inline score produced: the three minima are recomputed from the game's
    /// own OBB/MonumentInfo/DungeonGridInfo.SqrDistance and the score from its own GetDistanceScore,
    /// over every spawn, regardless of early exits. A record is emitted for exactly the old set —
    /// every candidate that reaches the tier check and passes the old min-distance gate — so
    /// tier-rejected candidates are still recorded (status 0). The game's own verdict and partial
    /// score are what the gates file adds. Self-check, logged per stage: a status-2 gameScore must
    /// equal the recomputed score, and no candidate the recomputed gate rejects may be accepted.
    /// </summary>
    internal static partial class MonumentScoreTrace
    {
        private static int _limit;
        private static StageScope _scope;
        private static int _count;
        private static int _acceptedOffset = -1;
        private static int _mismatches;
        private static MemoryStream _buffer, _gates;
        private static BinaryWriter _writer, _gateWriter;

        private static Func<float, PlaceMonuments.DistanceMode, float, int, int> _distanceScore;

        // TryFindSpawn's arguments, stashed by its prefix for the IL hooks below.
        private static PlaceMonuments _placer;
        private static Prefab<MonumentInfo> _prefab;
        private static IList _spawns;
        private static float _minSame, _minDifferent;
        private static int _priority;

        // The candidate between the tier hook and the TryGetDistanceScore hook.
        private static bool _pending, _gateRejected;
        private static int _fullScore;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_MONUMENT_SCORE");
            if (string.IsNullOrEmpty(spec) || !int.TryParse(spec.Trim(), out _limit) || _limit <= 0)
                return;

            _scope = new StageScope(Environment.GetEnvironmentVariable("MAPX_MONUMENT_FOLDER"),
                "monument/military_bases");

            var target = AccessTools.Method(typeof(PlaceMonuments), "TryFindSpawn");
            var scoreMethod = AccessTools.Method(typeof(PlaceMonuments), "GetDistanceScore");
            var spawnInfo = AccessTools.Inner(typeof(PlaceMonuments), "SpawnInfo");
            if (target == null || scoreMethod == null || spawnInfo == null)
            {
                Trace.Warn("monument score: PlaceMonuments.TryFindSpawn " + (target != null) + ", GetDistanceScore " +
                           (scoreMethod != null) + ", SpawnInfo " + (spawnInfo != null) + " — not patched, score streams will be EMPTY");
                return;
            }
            try
            {
                _distanceScore = (Func<float, PlaceMonuments.DistanceMode, float, int, int>)Delegate.CreateDelegate(
                    typeof(Func<float, PlaceMonuments.DistanceMode, float, int, int>), scoreMethod);
            }
            catch (Exception ex) { Trace.Warn("monument score: GetDistanceScore signature changed — " + ex.Message); return; }

            if (!BindDistanceFields(spawnInfo))
            {
                Trace.Warn("monument score: a SpawnInfo/TerrainPath field is missing — not patched, score streams will be EMPTY");
                return;
            }

            const int maxPrealloc = 64 * 1024 * 1024;
            _buffer = new MemoryStream(_limit < maxPrealloc / 72 ? _limit * 72 : maxPrealloc);
            _writer = new BinaryWriter(_buffer);
            _gates = new MemoryStream();
            _gateWriter = new BinaryWriter(_gates);
            harmony.Patch(target,
                prefix: new HarmonyMethod(AccessTools.Method(typeof(MonumentScoreTrace), nameof(Enter))),
                postfix: new HarmonyMethod(AccessTools.Method(typeof(MonumentScoreTrace), nameof(Leave))),
                transpiler: new HarmonyMethod(AccessTools.Method(typeof(MonumentScoreTrace), nameof(Transpiler))));
            Trace.Log("monument score: up to " + _limit + " candidates per stage during " + _scope.Describe());
        }

        internal static void StageStarted(string stage, object component, int order)
        {
            if (_writer == null || !_scope.Enter(stage, component, order)) return;
            _buffer.SetLength(0);
            _gates.SetLength(0);
            _count = 0;
            _mismatches = 0;
            _acceptedOffset = -1;
        }

        internal static void StageFinished(string stage)
        {
            if (_writer == null || !_scope.Leave(stage, out var order)) return;
            _acceptedOffset = -1;
            Trace.WriteBytes(StageScope.FileName("monument-scores", order), _buffer.ToArray());
            Trace.WriteBytes(StageScope.FileName("monument-score-gates", order), _gates.ToArray());
            Trace.Log("monument score: wrote " + _count + " candidates for order " + order);
            if (_mismatches > 0)
                Trace.Warn("monument score: order " + order + " — " + _mismatches + " candidate(s) where the game's " +
                           "TryGetDistanceScore disagrees with the recomputed distance gate/score; the recomputation is stale");
        }

        private static void Enter(PlaceMonuments __instance, Prefab<MonumentInfo> prefab, object spawns,
            float minDistanceSameType, float minDistanceDifferentType, int priorityScore)
        {
            _placer = __instance;
            _prefab = prefab;
            _spawns = spawns as IList;
            _minSame = minDistanceSameType;
            _minDifferent = minDistanceDifferentType;
            _priority = priorityScore;
            _pending = false;
        }

        private static void Leave()
        {
            _placer = null;
            _prefab = null;
            _spawns = null;
            _pending = false;
        }

        /// <summary>
        /// Hooks the result of `component.CheckTierPlacement(...)` (<see cref="Tier"/>), the result of
        /// `TryGetDistanceScore(..., num2, out score)` (<see cref="Scored"/>), and the `num2 = score`
        /// store that admits a candidate (<see cref="Accepted"/>). Each injection dups the bool the
        /// game is about to branch on, or sits before a store, so no branch target moves.
        /// </summary>
        private static IEnumerable<CodeInstruction> Transpiler(IEnumerable<CodeInstruction> instructions)
        {
            var code = new List<CodeInstruction>(instructions);

            var tierCall = IndexOfCall(code, AccessTools.Method(typeof(MonumentInfo), "CheckTierPlacement"));
            var distCall = IndexOfCall(code, AccessTools.Method(typeof(PlaceMonuments), "TryGetDistanceScore"));
            var posLoad = LoadStoredInto(code, "SpawnInfo", "position", true);
            var rotLoad = LoadStoredInto(code, "SpawnInfo", "rotation", true);
            var scaleLoad = LoadStoredInto(code, "SpawnInfo", "scale", true);
            var dungeonLoad = LoadStoredInto(code, "SpawnInfo", "dungeonEntrancePos", false);
            // TryGetDistanceScore's last two arguments are `num2` (the running best) and `out score`.
            var bestLoad = distCall >= 2 && IsLoad(code[distCall - 2]) ? Clone(code[distCall - 2]) : null;
            var scoreLoad = distCall >= 1 && IsAddressLoad(code[distCall - 1]) ? LoadOf(code[distCall - 1]) : null;
            var accept = bestLoad == null || scoreLoad == null ? -1
                : Accept(code, LocalIndex(scoreLoad), LocalIndex(bestLoad), distCall);
            if (tierCall < 0 || distCall < tierCall || posLoad == null || rotLoad == null || scaleLoad == null ||
                dungeonLoad == null || bestLoad == null || scoreLoad == null || accept < 0)
            {
                Trace.Warn("monument score: anchors not found (CheckTierPlacement " + tierCall + ", TryGetDistanceScore " +
                           distCall + ", pos " + (posLoad != null) + ", rot " + (rotLoad != null) + ", scale " +
                           (scaleLoad != null) + ", dungeonPos " + (dungeonLoad != null) + ", best " + (bestLoad != null) +
                           ", score " + (scoreLoad != null) + ", accept " + accept + ") — running unpatched, score streams will be EMPTY");
                return code;
            }

            // Descending, so an earlier insertion does not shift a later index.
            code.Insert(accept, new CodeInstruction(OpCodes.Call, AccessTools.Method(typeof(MonumentScoreTrace), nameof(Accepted))));
            code.InsertRange(distCall + 1, new[]
            {
                new CodeInstruction(OpCodes.Dup), scoreLoad,
                new CodeInstruction(OpCodes.Call, AccessTools.Method(typeof(MonumentScoreTrace), nameof(Scored))),
            });
            code.InsertRange(tierCall + 1, new[]
            {
                new CodeInstruction(OpCodes.Dup), CandidateIndex(code), posLoad, rotLoad, scaleLoad, dungeonLoad, Clone(bestLoad),
                new CodeInstruction(OpCodes.Call, AccessTools.Method(typeof(MonumentScoreTrace), nameof(Tier))),
            });

            Trace.Log("monument score: hooked CheckTierPlacement, TryGetDistanceScore (best local " +
                      LocalIndex(bestLoad) + ", score local " + LocalIndex(scoreLoad) + ") and the accept store");
            return code;
        }

        /// <summary>The `num2 = score` store after TryGetDistanceScore.</summary>
        private static int Accept(List<CodeInstruction> code, int scoreLocal, int bestLocal, int from)
        {
            for (var i = from + 1; i < code.Count; i++)
                if (IsStore(code[i]) && LocalIndex(code[i]) == bestLocal &&
                    IsLoad(code[i - 1]) && LocalIndex(code[i - 1]) == scoreLocal) return i;
            return -1;
        }

        /// <summary>The attempt loop's `i &lt; attempts` counter. Best effort: a missing k costs a join column.</summary>
        private static CodeInstruction CandidateIndex(List<CodeInstruction> code)
        {
            for (var i = 1; i + 1 < code.Count; i++)
            {
                if (code[i + 1].opcode != OpCodes.Blt && code[i + 1].opcode != OpCodes.Blt_S) continue;
                if (!IsArgLoad(code[i])) continue;
                if (IsLoad(code[i - 1]) && LocalIndex(code[i - 1]) >= 0) return Clone(code[i - 1]);
            }
            Trace.Warn("monument score: attempt counter not found — k is -1 in every record");
            return new CodeInstruction(OpCodes.Ldc_I4_M1);
        }

        internal static void Tier(bool passed, int k, Vector3 pos, Quaternion rot, Vector3 scale, Vector3 dungeonPos, int best)
        {
            _acceptedOffset = -1;
            _pending = false;
            _gateRejected = false;
            if (!_scope.Active || _prefab == null || _count >= _limit) return;

            Distances(pos, rot, scale, dungeonPos, out var same, out var different, out var dungeon);
            var entrance = _prefab.Component.DungeonEntrance;
            if (Root(same) < _minSame || Root(different) < _minDifferent ||
                (entrance != null && Root(dungeon) < entrance.MinDistance))
            {
                _gateRejected = true;
                return;
            }

            _fullScore = _priority + _distanceScore(same, _placer.DistanceSameType, 2f, _priority)
                                   + _distanceScore(different, _placer.DistanceDifferentType, 1f, _priority);
            _count++;
            _writer.Write(_prefab.ID);
            _writer.Write(k);
            Write(pos);
            _writer.Write(rot.x);
            _writer.Write(rot.y);
            _writer.Write(rot.z);
            _writer.Write(rot.w);
            Write(scale);
            _writer.Write(Root(same));
            _writer.Write(Root(different));
            _writer.Write(Root(dungeon));
            _writer.Write(_fullScore);
            _writer.Write(best);
            _writer.Write(0);
            if (passed) { _pending = true; return; }
            _gateWriter.Write(0);
            _gateWriter.Write(0);
        }

        internal static void Scored(bool result, int gameScore)
        {
            if (_gateRejected && result) _mismatches++;
            if (!_pending) return;
            _pending = false;
            if (result && gameScore != _fullScore) _mismatches++;
            _gateWriter.Write(result ? 2 : 1);
            _gateWriter.Write(gameScore);
            if (result) _acceptedOffset = (int)_buffer.Position - 4;
        }

        /// Patches the flag in place: acceptance is only known several gates later, and no other
        /// candidate is written in between.
        internal static void Accepted()
        {
            if (_acceptedOffset < 0) return;
            _buffer.GetBuffer()[_acceptedOffset] = 1;
            _acceptedOffset = -1;
        }

        private static void Write(Vector3 v)
        {
            _writer.Write(v.x);
            _writer.Write(v.y);
            _writer.Write(v.z);
        }
    }
}
