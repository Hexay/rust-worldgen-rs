using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Every candidate `PlaceMonumentsRoadside.Process` scored, and each gate's verdict on it.
    ///
    /// The placer's gate counters are totals over eight shuffled rounds, so once the port's accepted
    /// set drifts they compare different candidates and cannot name the gate. This stream can: the
    /// port emits the same rows and the first differing row is the address.
    ///
    /// Rows, in call order — `[kind, prefab, pos bits, rot bits, a, b]`:
    ///   cand     GetDistanceInfo (prefix): a = accepted so far this round
    ///   dist     GetDistanceInfo (postfix): a, b = minDistanceSameType, minDistanceDifferentType bits
    ///   filters / anchors / placement / checks / water / volumes / envtype: a = verdict (0/1)
    ///   anchors' b is the anchored pos (the call rewrites it by ref)
    ///   blend    HeightBlendOverlapsTopology, new on 27148878 between placement and checks:
    ///            a = 1 means it overlaps, i.e. the candidate is REJECTED (inverted vs the others)
    ///
    /// Round boundaries are not marked: `cand`'s accepted count resets to 0 at each, which is enough.
    /// MAPX_ROADSIDE_TRACE=&lt;count&gt; caps rows per stage; output is roadside-&lt;order&gt;.json.
    /// </summary>
    internal static class RoadsideTrace
    {
        private const string Stage = "PlaceMonumentsRoadside";
        private static int _limit;
        private static int _order = -1;
        private static int _dropped;
        private static bool _enabled;
        private static FieldInfo _same;
        private static FieldInfo _different;
        private static readonly List<object> _rows = new List<object>();

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_ROADSIDE_TRACE");
            if (string.IsNullOrEmpty(spec) || !int.TryParse(spec.Trim(), out _limit) || _limit <= 0)
                return;

            var distance = AccessTools.Method(typeof(PlaceMonumentsRoadside), "GetDistanceInfo");
            if (distance == null) { Trace.Warn("roadside trace: GetDistanceInfo not found — no candidate rows, trace off"); return; }
            harmony.Patch(distance, new HarmonyMethod(AccessTools.Method(typeof(RoadsideTrace), nameof(CandidatePrefix))));
            // Separate: a postfix on a private struct return is the patch most likely to be refused,
            // and losing the distances must not lose the candidate stream.
            try
            {
                var info = distance.ReturnType;
                _same = AccessTools.Field(info, "minDistanceSameType");
                _different = AccessTools.Field(info, "minDistanceDifferentType");
                harmony.Patch(distance, postfix: new HarmonyMethod(AccessTools.Method(typeof(RoadsideTrace), nameof(DistancePostfix))));
            }
            catch (Exception ex) { Trace.Warn("roadside trace: no distance rows — " + ex.Message); }

            var gates = 0;
            gates += PatchGate(harmony, typeof(Prefab), "ApplyTerrainFilters", "filters", null);
            gates += PatchGate(harmony, typeof(Prefab), "ApplyTerrainAnchors", "anchors", typeof(TerrainAnchorMode));
            gates += PatchGate(harmony, typeof(MonumentInfo), "CheckPlacement", "placement", null);
            gates += PatchGate(harmony, typeof(Prefab), "HeightBlendOverlapsTopology", "blend", null);
            gates += PatchGate(harmony, typeof(Prefab), "ApplyTerrainChecks", "checks", null);
            gates += PatchGate(harmony, typeof(Prefab), "ApplyWaterChecks", "water", null);
            gates += PatchGate(harmony, typeof(Prefab), "ApplyEnvironmentVolumeChecks", "volumes", null);
            gates += PatchGate(harmony, typeof(Prefab), "CheckEnvironmentVolumes", "envtype", null);

            _enabled = true;
            Trace.Log("roadside trace: enabled (" + gates + " gate methods, up to " + _limit + " rows per stage)");
        }

        /// <summary>One overload per gate: the one whose parameters do not include
        /// <paramref name="exclude"/>. ApplyTerrainAnchors' four-argument form forwards to the
        /// five-argument one, so patching both would record every anchor twice.</summary>
        private static int PatchGate(Harmony harmony, Type type, string name, string kind, Type exclude)
        {
            foreach (var method in type.GetMethods(BindingFlags.Instance | BindingFlags.Public))
            {
                if (method.Name != name) continue;
                if (exclude != null && Array.Exists(method.GetParameters(), p => p.ParameterType == exclude)) continue;
                try
                {
                    Kinds[method] = kind;
                    var postfix = kind == "anchors" ? nameof(AnchorsPostfix) : nameof(GatePostfix);
                    harmony.Patch(method,
                        new HarmonyMethod(AccessTools.Method(typeof(RoadsideTrace), nameof(GatePrefix))),
                        new HarmonyMethod(AccessTools.Method(typeof(RoadsideTrace), postfix)));
                    return 1;
                }
                catch (Exception ex) { Trace.Warn("roadside trace: " + name + " — " + ex.Message); return 0; }
            }
            Trace.Warn("roadside trace: " + type.Name + "." + name + " not found");
            return 0;
        }

        private static readonly Dictionary<MethodBase, string> Kinds = new Dictionary<MethodBase, string>();

        internal static void StageStarted(string stage, int order)
        {
            if (!_enabled || stage != Stage) return;
            _order = order;
            _dropped = 0;
            _rows.Clear();
        }

        internal static void StageFinished(string stage)
        {
            if (!_enabled || stage != Stage || _order < 0) return;
            var order = _order;
            _order = -1;
            if (_rows.Count == 0) { Trace.Warn("roadside trace: order " + order + " recorded no rows"); return; }
            Trace.WriteJson("roadside-" + order.ToString("D3") + ".json", _rows);
            Trace.Log("roadside trace: order " + order + " wrote " + _rows.Count + " rows"
                + (_dropped > 0 ? " (" + _dropped + " dropped — raise MAPX_ROADSIDE_TRACE)" : ""));
        }

        private static void CandidatePrefix(object[] __args)
        {
            if (_order < 0) return;
            var accepted = (__args[0] as ICollection)?.Count ?? -1;
            Row("cand", (__args[1] as Prefab)?.Name, (Vector3)__args[2], (Quaternion)__args[3], accepted, null);
        }

        private static void DistancePostfix(object __result)
        {
            if (_order < 0 || __result == null) return;
            Row("dist", null, Vector3.zero, Quaternion.identity,
                Bits((float)_same.GetValue(__result)), Bits((float)_different.GetValue(__result)));
        }

        // The anchor call rewrites pos by ref, so the pose is taken before it and the result after.
        private static void GatePrefix(object[] __args, out Vector3 __state) =>
            __state = __args.Length > 0 && __args[0] is Vector3 v ? v : Vector3.zero;

        private static void GatePostfix(object __instance, object[] __args, MethodBase __originalMethod, bool __result, Vector3 __state)
        {
            if (_order < 0) return;
            var kind = Kinds.TryGetValue(__originalMethod, out var k) ? k : __originalMethod.Name;
            var name = __instance is Prefab prefab ? prefab.Name : (__instance as Component)?.name;
            var rot = __args.Length > 1 && __args[1] is Quaternion q ? q : Quaternion.identity;
            Row(kind, name, __state, rot, __result ? 1 : 0, null);
        }

        // Named `ref pos` rather than __args: whether __args sees a by-ref write is Harmony-version lore.
        private static void AnchorsPostfix(Prefab __instance, ref Vector3 pos, Quaternion rot, bool __result, Vector3 __state)
        {
            if (_order < 0) return;
            Row("anchors", __instance.Name, __state, rot, __result ? 1 : 0, V(pos));
        }

        private static void Row(string kind, string prefab, Vector3 pos, Quaternion rot, object a, object b)
        {
            if (_rows.Count >= _limit) { _dropped++; return; }
            _rows.Add(new object[]
            {
                kind, prefab == null ? null : PrefabRules.Stem(prefab),
                V(pos), new[] { Bits(rot.x), Bits(rot.y), Bits(rot.z), Bits(rot.w) }, a, b,
            });
        }

        private static uint[] V(Vector3 v) => new[] { Bits(v.x), Bits(v.y), Bits(v.z) };

        private static uint Bits(float f) => BitConverter.ToUInt32(BitConverter.GetBytes(f), 0);
    }
}
