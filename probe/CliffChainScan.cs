using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The `scan` row: one per PlaceCliffs.TryScanChild call.
    ///
    /// 27148878 moved the scale x rotation x offset search into ScanChild, memoised per root dart by
    /// (childConnection, connectionPos, parentRot) in `childScans` (cliffs-decor.md, PlaceCliffs).
    /// A memo hit evaluates no gate, so without this row a repeated scan would leave no trace and
    /// the chain's rows would be silently sparse. Row fields: prefab = the child, position =
    /// connectionPos, rotation = parentRot, scale = (1,1,1) filler, result = scan.found; `memo` is true for a hit (no gate
    /// rows precede it) and false for a fresh scan (its gate rows precede it); `scan` holds the
    /// returned pose and angle. A memo hit is detected by `childScans` not growing.
    /// </summary>
    internal static partial class CliffChainTrace
    {
        private static FieldInfo _childScans;
        private static FieldInfo _scanPos, _scanRot, _scanScale, _scanAngle;

        private static void PatchScan(Harmony harmony)
        {
            var target = AccessTools.Method(typeof(PlaceCliffs), "TryScanChild");
            var scanType = AccessTools.Inner(typeof(PlaceCliffs), "ChildScan");
            _childScans = AccessTools.Field(typeof(PlaceCliffs), "childScans");
            if (target == null || scanType == null || _childScans == null)
            {
                Trace.Warn("cliff chain: PlaceCliffs.TryScanChild " + (target != null) + ", ChildScan " + (scanType != null) +
                           ", childScans " + (_childScans != null) + " — no scan rows; memo hits will be INVISIBLE");
                return;
            }
            _scanPos = AccessTools.Field(scanType, "pos");
            _scanRot = AccessTools.Field(scanType, "rot");
            _scanScale = AccessTools.Field(scanType, "scale");
            _scanAngle = AccessTools.Field(scanType, "angle");
            try
            {
                harmony.Patch(target,
                    new HarmonyMethod(AccessTools.Method(typeof(CliffChainTrace), nameof(ScanPrefix))),
                    new HarmonyMethod(AccessTools.Method(typeof(CliffChainTrace), nameof(ScanPostfix))));
            }
            catch (Exception ex) { Trace.Warn("cliff chain: cannot patch TryScanChild — " + ex.Message + "; memo hits will be INVISIBLE"); }
        }

        private static void ScanPrefix(PlaceCliffs __instance, out int __state) =>
            __state = (_childScans.GetValue(__instance) as ICollection)?.Count ?? -1;

        private static void ScanPostfix(PlaceCliffs __instance, Prefab childPrefab, PrefabAttribute childConnection,
            Vector3 connectionPos, Quaternion parentRot, bool __result, int __state)
        {
            if (!_enabled || _depth == 0 || _order < 0) return;
            var memo = _childScans.GetValue(__instance) as IDictionary;
            var extra = new Dictionary<string, object> { { "memo", memo != null && memo.Count == __state } };
            var scan = memo?[(childConnection, connectionPos, parentRot)];
            if (scan != null && _scanPos != null && _scanRot != null && _scanScale != null && _scanAngle != null)
                extra["scan"] = new Dictionary<string, object>
                {
                    { "position", PrefabRules.V((Vector3)_scanPos.GetValue(scan)) },
                    { "rotation", PrefabRules.Q((Quaternion)_scanRot.GetValue(scan)) },
                    { "scale", PrefabRules.V((Vector3)_scanScale.GetValue(scan)) },
                    { "angle", _scanAngle.GetValue(scan) },
                };
            Row("scan", childPrefab, connectionPos, parentRot, Vector3.one, __result, extra);
        }
    }
}
