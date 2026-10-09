using System;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The two matrices <c>TerrainPlacement.Apply</c> is handed, per placement, per spawned prefab.
    ///
    /// `TerrainPlacementEx.ApplyTerrainPlacements` composes them and passes them straight down:
    ///
    /// <code>
    /// Vector3 pos2 = pos + rot * Vector3.Scale(placement.worldPosition, scale);
    /// Quaternion q = rot * placement.worldRotation;
    /// Matrix4x4 localToWorld = Matrix4x4.TRS(pos2, q, scale);
    /// Matrix4x4 inverse = localToWorld.inverse;
    /// placements[i].Apply(localToWorld, inverse);
    /// </code>
    ///
    /// Everything downstream of that — every uv handed to GetInterpolatedHalf, and so every stamped
    /// texel — is a function of those 32 floats and nothing else. The Mountain residual is localised
    /// to a sub-2-ulp difference in that uv, and an f64 reference inverse scores WORSE than the
    /// port's current transcription (522/27/501 against 470/21/421), which says the game is not
    /// computing an accurate inverse and that no amount of re-deriving it offline will settle the
    /// question. The only thing that can is the game's own 32 floats. Hence this file.
    ///
    /// A POSTFIX, not a transpiler. The matrices are loop locals, but they are a pure function of
    /// arguments this postfix also receives, computed by the same `Matrix4x4.TRS` and
    /// `Matrix4x4.inverse` in the same process — so recomputing them here is bit-identical to what
    /// Apply consumed, and it cannot desync the way an IL anchor can. MonumentScoreTrace is the
    /// cautionary tale: its anchors silently stopped binding when build 287 moved the loop.
    ///
    /// FLOATS ARE DUMPED TWICE, as decimal and as raw IEEE-754 bits. The decimal form is readable
    /// and is what every other artefact in a trace uses; the bits are what makes this artefact
    /// usable at all, because the whole question is worth less than a ulp and Json.NET's "R" format
    /// is not something to stake a ulp on. A reader should prefer `*Bits` and treat the decimals as
    /// a comment.
    ///
    /// MATRIX ORDER: the 16 entries are ROW-MAJOR — m00 m01 m02 m03 m10 … m33, i.e. `m[row, col]`
    /// with row varying slowest. That is NOT Unity's own `Matrix4x4[int]` indexer, which is column
    /// major. Stated because getting it wrong transposes a rotation and still looks plausible.
    ///
    /// MAPX_PLACEMENT_MATRIX enables it, off by default: `*` for every placement, or a
    /// comma-separated list of substrings matched against the placement's `fullName` (the prefab
    /// asset path) — `mountain` is the scoping a Mountains capture wants. Output is
    /// placement-matrices.json.
    /// </summary>
    internal static class PlacementMatrixDump
    {
        /// One monument places one or two placements; a whole-run capture with `*` reaches a few
        /// hundred. Anything past this is a scope that was meant to be narrower.
        private const int MaxRecords = 20000;

        private const int FlushEvery = 64;

        private static readonly object Gate = new object();
        private static readonly List<object> Records = new List<object>();

        private static bool _enabled;
        private static bool _capped;
        /// null means "every placement"; otherwise fullName must contain one of these.
        private static string[] _scope;
        private static int _written = -1;
        private static int _sinceFlush;

        internal static void Patch(Harmony harmony)
        {
            var spec = (Environment.GetEnvironmentVariable("MAPX_PLACEMENT_MATRIX") ?? string.Empty).Trim();
            if (spec.Length == 0 || spec == "0") return;
            _scope = spec == "*" ? null : Terms(spec);

            // Resolved by signature rather than by name: TerrainPlacementEx declares two overloads of
            // ApplyTerrainPlacements and AccessTools matches the name first, which would take the
            // three-argument one that merely forwards to this.
            var target = AccessTools.Method(typeof(TerrainPlacementEx), "ApplyTerrainPlacements", new[]
            {
                typeof(Transform), typeof(TerrainPlacement[]), typeof(Vector3), typeof(Quaternion), typeof(Vector3),
            });
            if (target == null)
            {
                Trace.Warn("placement matrix: TerrainPlacementEx.ApplyTerrainPlacements(Transform, TerrainPlacement[], Vector3, Quaternion, Vector3) not found");
                return;
            }
            harmony.Patch(target, postfix: new HarmonyMethod(Self(nameof(ApplyPostfix))));

            // ApplyTerrainModifiers as well, and for one reason: a monument whose prefab carries
            // modifiers but NO TerrainPlacement never reaches the postfix above, so it had no record
            // and the port fell back to landmarks.json's Transform readback — one to two ulps out,
            // applied to its modifiers. Measured at size 1000: PlaceMonumentsOffshore @147 and
            // "Lighthouses" @149, three monuments between them, passing on luck rather than proof.
            // Same overload trap as above, so resolved by signature.
            var modifiers = AccessTools.Method(typeof(TerrainModifierEx), "ApplyTerrainModifiers", new[]
            {
                typeof(Transform), typeof(TerrainModifier[]), typeof(Vector3), typeof(Quaternion), typeof(Vector3),
            });
            if (modifiers == null)
                Trace.Warn("placement matrix: TerrainModifierEx.ApplyTerrainModifiers(5-arg) not found — modifier-only monuments stay uncovered");
            else
                harmony.Patch(modifiers, postfix: new HarmonyMethod(Self(nameof(ModifierPostfix))));

            // Its own flush hook, so no other file needs an edit; Finish() is idempotent.
            var save = typeof(WorldSerialization).GetMethod("Save",
                BindingFlags.Instance | BindingFlags.Public, null, new[] { typeof(string) }, null);
            if (save != null) harmony.Patch(save, new HarmonyMethod(Self(nameof(SavePrefix))));

            _enabled = true;
            Trace.Log("placement matrix: enabled (" + (_scope == null ? "every placement" : string.Join(", ", _scope)) + ")");
        }

        private static void ApplyPostfix(TerrainPlacement[] placements, Vector3 pos, Quaternion rot, Vector3 scale)
        {
            if (!_enabled || placements == null || placements.Length == 0) return;
            try
            {
                for (var i = 0; i < placements.Length; i++) Capture(placements, i, pos, rot, scale);
            }
            catch (Exception e) { Trace.Warn("placement matrix: " + e.Message); }
        }

        private static void SavePrefix() => Finish();

        /// <summary>
        /// Flushed per stage as well as on Save, because the capture that needs this most is the one
        /// that never reaches Save: a Mountains capture stops at order 11 by design, and at ~2
        /// records a run FlushEvery would never fire. Idempotent — Finish() no-ops when the count
        /// has not moved.
        /// </summary>
        internal static void StageFinished() => Finish();

        internal static void Finish()
        {
            if (!_enabled) return;
            lock (Gate)
            {
                if (Records.Count == _written) return;
                Trace.WriteJson("placement-matrices.json", new Dictionary<string, object>
                {
                    { "scope", _scope == null ? "*" : string.Join(",", _scope) },
                    { "capped", _capped },
                    // Row-major, m[row, col]. See the class comment; a reader that assumes Unity's
                    // column-major indexer transposes every rotation and still parses.
                    { "matrixOrder", "row-major m00 m01 m02 m03 m10 ... m33" },
                    { "records", Records },
                });
                Trace.Log("placement matrix: wrote " + Records.Count + " records");
                _written = Records.Count;
            }
        }

        /// <summary>
        /// The monument transform for a prefab that has modifiers. Carries NO matrices: modifiers
        /// take pos/rot/scale directly and never compose a localToWorld, so emitting one here would
        /// be inventing a quantity the game did not compute. A reader wants only the transform.
        /// </summary>
        private static void ModifierPostfix(TerrainModifier[] modifiers, Vector3 pos, Quaternion rot, Vector3 scale)
        {
            if (!_enabled || modifiers == null || modifiers.Length == 0) return;
            try
            {
                var first = modifiers[0];
                if (first == null) return;
                if (_scope != null && !InScope(first.fullName) && !InScope(first.hierachyName)) return;

                lock (Gate)
                {
                    if (Records.Count >= MaxRecords)
                    {
                        if (!_capped) Trace.Warn("placement matrix: capped at " + MaxRecords + " records — narrow MAPX_PLACEMENT_MATRIX");
                        _capped = true;
                        return;
                    }
                    Records.Add(new Dictionary<string, object>
                    {
                        { "order", StagePatches.CurrentOrder },
                        { "stage", StagePatches.CurrentStage },
                        // One record per monument, not per modifier: unlike placements, nothing here
                        // varies across the array, so index is always 0 and a reader's
                        // "keep index == 0" rule holds for both kinds without a special case.
                        { "index", 0 },
                        { "count", modifiers.Length },
                        { "source", "modifier" },
                        { "type", first.GetType().Name },
                        { "fullName", first.fullName },
                        { "hierarchyName", first.hierachyName },
                        { "prefabID", first.prefabID },
                        { "pos", V(pos) },
                        { "rot", Q(rot) },
                        { "scale", V(scale) },
                    });
                }
            }
            catch (Exception e) { Trace.Warn("placement matrix (modifier): " + e.Message); }
        }

        private static void Capture(TerrainPlacement[] placements, int index, Vector3 pos, Quaternion rot, Vector3 scale)
        {
            var placement = placements[index];
            if (placement == null) return;
            if (_scope != null && !InScope(placement.fullName) && !InScope(placement.hierachyName)) return;

            lock (Gate)
            {
                if (Records.Count >= MaxRecords)
                {
                    if (!_capped) Trace.Warn("placement matrix: capped at " + MaxRecords + " records — narrow MAPX_PLACEMENT_MATRIX");
                    _capped = true;
                    return;
                }
            }

            // The three lines of ApplyTerrainPlacements, re-executed on the same inputs by the same
            // native TRS and inverse. Not a model of them — the calls themselves.
            var pos2 = pos + rot * Vector3.Scale(placement.worldPosition, scale);
            var q = rot * placement.worldRotation;
            var localToWorld = Matrix4x4.TRS(pos2, q, scale);
            var inverse = localToWorld.inverse;

            var record = new Dictionary<string, object>
            {
                { "order", StagePatches.CurrentOrder },
                { "stage", StagePatches.CurrentStage },
                { "index", index },
                { "count", placements.Length },
                { "source", "placement" },
                { "type", placement.GetType().Name },
                { "fullName", placement.fullName },
                { "hierarchyName", placement.hierachyName },
                { "prefabID", placement.prefabID },
                // The inputs, so a port can check its own composition before blaming the inverse.
                { "pos", V(pos) },
                { "rot", Q(rot) },
                { "scale", V(scale) },
                { "worldPosition", V(placement.worldPosition) },
                { "worldRotation", Q(placement.worldRotation) },
                { "size", V(placement.size) },
                { "extents", V(placement.extents) },
                { "offset", V(placement.offset) },
                // The derived intermediates, so a mismatch is attributable to one of the three lines.
                { "pos2", V(pos2) },
                { "q", Q(q) },
                { "localToWorld", Floats(localToWorld) },
                { "localToWorldBits", Bits(localToWorld) },
                { "worldToLocal", Floats(inverse) },
                { "worldToLocalBits", Bits(inverse) },
            };

            lock (Gate)
            {
                Records.Add(record);
                if (++_sinceFlush < FlushEvery) return;
                _sinceFlush = 0;
            }
            Finish();
        }

        private static List<float> Floats(Matrix4x4 m)
        {
            var values = new List<float>(16);
            for (var row = 0; row < 4; row++)
                for (var column = 0; column < 4; column++)
                    values.Add(m[row, column]);
            return values;
        }

        private static List<uint> Bits(Matrix4x4 m)
        {
            var values = new List<uint>(16);
            for (var row = 0; row < 4; row++)
                for (var column = 0; column < 4; column++)
                    values.Add(Raw(m[row, column]));
            return values;
        }

        private static uint Raw(float value) => BitConverter.ToUInt32(BitConverter.GetBytes(value), 0);

        private static bool InScope(string name)
        {
            if (string.IsNullOrEmpty(name)) return false;
            foreach (var term in _scope)
                if (name.IndexOf(term, StringComparison.OrdinalIgnoreCase) >= 0) return true;
            return false;
        }

        private static string[] Terms(string spec)
        {
            var terms = new List<string>();
            foreach (var part in spec.Split(','))
                if (part.Trim().Length > 0) terms.Add(part.Trim());
            return terms.ToArray();
        }

        private static MethodInfo Self(string name) =>
            AccessTools.Method(typeof(PlacementMatrixDump), name);

        /// Decimal AND raw bits, for the reason in the class comment.
        private static Dictionary<string, object> V(Vector3 v) => new Dictionary<string, object>
        {
            { "x", v.x }, { "y", v.y }, { "z", v.z },
            { "bits", new List<uint> { Raw(v.x), Raw(v.y), Raw(v.z) } },
        };

        private static Dictionary<string, object> Q(Quaternion q) => new Dictionary<string, object>
        {
            { "x", q.x }, { "y", q.y }, { "z", q.z }, { "w", q.w },
            { "bits", new List<uint> { Raw(q.x), Raw(q.y), Raw(q.z), Raw(q.w) } },
        };
    }
}
