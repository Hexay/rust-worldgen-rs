using System;
using System.Collections.Generic;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Every candidate pose `PlaceCliffs.Place&lt;,&gt;` evaluated, and the gate that rejected it.
    ///
    /// The port reproduces order 109's shape exactly — 99,999 darts, 4 `AddPrefab`s, 3 of them at
    /// bit-identical positions — and puts the single chained link in the wrong place. The evidence
    /// narrows the fault to "some gate accepted a pose at scale 1.0 that the game rejected", because
    /// the game's committed link is at `scale 0.9`, the second rung of a two-rung ladder, while the
    /// port's is at the first pose of the first rung. That is one of six gates at one of two scales,
    /// and BIT-EXACT-METHOD §4 is explicit that guessing between them is the failure mode, not the
    /// method. This turns the scalar into an address.
    ///
    /// <b>No transpiler.</b> `Place&lt;ParentSocketType, ChildSocketType&gt;` is a private generic
    /// method with six gates in one `||` chain, so IL anchors would be both fragile and ambiguous.
    /// Instead the two non-generic entry points — `PlaceMale` and `PlaceFemale` — bracket a depth
    /// counter, and the gate methods are patched with plain postfixes that only record while that
    /// depth is non-zero. Recursion nests naturally.
    ///
    /// <b>The pose is the join key, not (j, k, offset).</b> Those three are locals the port can
    /// re-derive from a pose it already computes, and reading them out would need the transpiler
    /// this design exists to avoid. What cannot be re-derived is *which gate said no*, and that is
    /// exactly what a postfix on each gate records.
    ///
    /// The six records per pose, in the order `Place` evaluates them:
    ///
    ///   decor    ApplyDecorComponents — its presence proves the pose passed the three gates that
    ///            leave no other trace (pivot filter vs 0.5, terrain-height band, slope cutoff), so
    ///            a pose that never appears at all was rejected by one of those.
    ///   anchors  ApplyTerrainAnchors      checks  ApplyTerrainChecks
    ///   filters  ApplyTerrainFilters      water   ApplyWaterChecks
    ///   volumes  ApplyEnvironmentVolumeChecks
    ///
    /// Note the repeat order is NOT the dart's order — anchors, checks, then filters. A port that
    /// reuses the dart ordering rejects different candidates, which is one of the things this file
    /// is here to catch.
    ///
    /// MAPX_CLIFF_CHAIN_TRACE=&lt;count&gt; records up to that many rows per stage; output is
    /// cliff-chain-&lt;order&gt;.json.
    ///
    /// On 27148878 the gates run inside a memoised ScanChild; every TryScanChild call also emits a
    /// `scan` row, including memo hits that evaluate no gate — see CliffChainScan.cs.
    /// </summary>
    internal static partial class CliffChainTrace
    {
        private static int _limit;
        private static int _depth;
        private static int _order = -1;
        private static string _stage;
        private static bool _enabled;
        private static readonly List<object> _rows = new List<object>();
        /// Chain calls entered during this stage. Separates "the chain never ran" from "the chain ran
        /// and recorded nothing", which are different bugs and look identical in an empty file.
        private static int _entered;
        private static int _dropped;

        internal static void Patch(Harmony harmony)
        {
            var spec = Environment.GetEnvironmentVariable("MAPX_CLIFF_CHAIN_TRACE");
            if (string.IsNullOrEmpty(spec) || !int.TryParse(spec.Trim(), out _limit) || _limit <= 0)
                return;

            // The two non-generic wrappers around the generic body. Patching these rather than
            // Place<,> is what keeps this transpiler-free.
            var brackets = 0;
            foreach (var name in new[] { "PlaceMale", "PlaceFemale" })
            {
                var target = AccessTools.Method(typeof(PlaceCliffs), name);
                if (target == null) { Trace.Warn("cliff chain: PlaceCliffs." + name + " not found"); continue; }
                try
                {
                    harmony.Patch(target,
                        new HarmonyMethod(AccessTools.Method(typeof(CliffChainTrace), nameof(Enter))),
                        new HarmonyMethod(AccessTools.Method(typeof(CliffChainTrace), nameof(Leave))));
                    brackets++;
                }
                catch (Exception ex) { Trace.Warn("cliff chain: cannot patch " + name + " — " + ex.Message); }
            }
            if (brackets == 0)
            {
                Trace.Warn("cliff chain: neither entry point patched — nothing would be scoped, so the trace is off");
                return;
            }

            PatchScan(harmony);

            var gates = 0;
            gates += PatchGate(harmony, "ApplyDecorComponents", nameof(DecorPrefix), null);
            gates += PatchGate(harmony, "ApplyTerrainAnchors", null, nameof(AnchorsPostfix));
            gates += PatchGate(harmony, "ApplyTerrainChecks", null, nameof(ChecksPostfix));
            gates += PatchGate(harmony, "ApplyTerrainFilters", null, nameof(FiltersPostfix));
            gates += PatchGate(harmony, "ApplyWaterChecks", null, nameof(WaterPostfix));
            gates += PatchGate(harmony, "ApplyEnvironmentVolumeChecks", null, nameof(VolumesPostfix));
            if (gates == 0)
            {
                Trace.Warn("cliff chain: no gate patched — the trace would record poses with no verdict");
                return;
            }

            _enabled = true;
            Trace.Log("cliff chain: enabled (" + brackets + " entry points, " + gates
                + " gate methods, up to " + _limit + " rows per stage)");
        }

        /// <summary>Every overload: `ApplyTerrainAnchors` has two and which one the chain calls is
        /// not something to assume.</summary>
        private static int PatchGate(Harmony harmony, string name, string prefix, string postfix)
        {
            var patched = 0;
            foreach (var method in typeof(Prefab).GetMethods())
            {
                if (method.Name != name || method.IsStatic) continue;
                try
                {
                    harmony.Patch(method,
                        prefix == null ? null : new HarmonyMethod(AccessTools.Method(typeof(CliffChainTrace), prefix)),
                        postfix == null ? null : new HarmonyMethod(AccessTools.Method(typeof(CliffChainTrace), postfix)));
                    patched++;
                }
                catch (Exception ex) { Trace.Warn("cliff chain: " + name + " — " + ex.Message); }
            }
            if (patched == 0) Trace.Warn("cliff chain: Prefab." + name + " not found");
            return patched;
        }

        // ---------------------------------------------------------------- stage boundaries

        /// <summary>
        /// ProceduralComponent boundaries only, the same guard and the same precedent as
        /// <see cref="Snapshots"/>.Dump and <see cref="EnvironmentVolumeDump"/>. Not a performance
        /// note here but a correctness one: the MonumentNode and ProceduralObject tiers fire inside
        /// a stage, and clearing `_rows` on each of them would discard the very rows the enclosing
        /// PlaceCliffs stage is being traced for.
        /// </summary>
        internal static void StageStarted(string stage, int order, bool component)
        {
            if (!_enabled || !component) return;
            _stage = stage;
            _order = order;
            _depth = 0;
            _entered = 0;
            _dropped = 0;
            _rows.Clear();
        }

        /// <summary>
        /// Writes only for a stage that actually ran the chain, and refuses to write an empty file
        /// for one that did — DungeonDump's lesson, which has cost this session two rounds: a probe
        /// that silently emits nothing reads downstream as "the stage did nothing".
        /// </summary>
        internal static void StageFinished(string stage, bool component)
        {
            if (!_enabled || !component || _order < 0) return;
            var order = _order;
            _order = -1;

            if (_entered == 0) return;
            if (_rows.Count == 0)
            {
                Trace.Warn("cliff chain: order " + order + " entered the chain " + _entered
                    + " time(s) and recorded NO gate calls — the gate patches are not firing, "
                    + "and an empty file would read as 'the chain evaluated nothing'");
                return;
            }

            Trace.WriteJson("cliff-chain-" + order.ToString("D3") + ".json", _rows);
            Trace.Log("cliff chain: order " + order + " wrote " + _rows.Count + " rows from "
                + _entered + " chain call(s)"
                + (_dropped > 0 ? " (" + _dropped + " dropped at the limit — raise MAPX_CLIFF_CHAIN_TRACE)" : ""));
        }

        // ---------------------------------------------------------------- scope

        private static void Enter(Prefab parentPrefab, Vector3 parentPos, Quaternion parentRot, Vector3 parentScale)
        {
            if (!_enabled) return;
            if (_depth++ == 0) _entered++;
            Row("enter", parentPrefab, parentPos, parentRot, parentScale, null);
        }

        private static void Leave()
        {
            if (!_enabled) return;
            // Recorded before the decrement: Row() drops anything at depth 0, so decrementing first
            // would silently discard the outermost exit and mis-depth every inner one.
            Row("exit", null, Vector3.zero, Quaternion.identity, Vector3.one, null);
            if (_depth > 0) _depth--;
        }

        // ---------------------------------------------------------------- gates

        /// Prefix, not postfix: the three `ref` arguments are rewritten by the call, and the pose the
        /// gate chain then evaluates is the one *after* it — but the pose that identifies the
        /// candidate, and that a port computes from (j, k, offset), is the one before.
        private static void DecorPrefix(Prefab __instance, ref Vector3 pos, ref Quaternion rot, ref Vector3 scale) =>
            Row("decor", __instance, pos, rot, scale, null);

        private static void AnchorsPostfix(Prefab __instance, ref Vector3 pos, Quaternion rot, Vector3 scale, bool __result) =>
            Row("anchors", __instance, pos, rot, scale, __result);

        private static void ChecksPostfix(Prefab __instance, Vector3 pos, Quaternion rot, Vector3 scale, bool __result) =>
            Row("checks", __instance, pos, rot, scale, __result);

        private static void FiltersPostfix(Prefab __instance, Vector3 pos, Quaternion rot, Vector3 scale, bool __result) =>
            Row("filters", __instance, pos, rot, scale, __result);

        private static void WaterPostfix(Prefab __instance, Vector3 pos, Quaternion rot, Vector3 scale, bool __result) =>
            Row("water", __instance, pos, rot, scale, __result);

        private static void VolumesPostfix(Prefab __instance, Vector3 pos, Quaternion rot, Vector3 scale, bool __result) =>
            Row("volumes", __instance, pos, rot, scale, __result);

        private static void Row(string kind, Prefab prefab, Vector3 pos, Quaternion rot, Vector3 scale, bool? result,
            Dictionary<string, object> extra = null)
        {
            // The gate methods are called by the dart loop too; only chain calls are in scope.
            if (!_enabled || _depth == 0 || _order < 0) return;
            if (_rows.Count >= _limit) { _dropped++; return; }

            var row = new Dictionary<string, object>
            {
                { "order", _order },
                { "stage", _stage },
                { "depth", _depth },
                { "kind", kind },
                { "prefabId", prefab != null ? (object)prefab.ID : null },
                { "prefabName", prefab != null ? PrefabRules.Stem(prefab.Name) : null },
                { "position", PrefabRules.V(pos) },
                { "rotation", PrefabRules.Q(rot) },
                { "scale", PrefabRules.V(scale) },
                { "result", result },
            };
            if (extra != null) foreach (var pair in extra) row[pair.Key] = pair.Value;
            _rows.Add(row);
        }
    }
}
