using System;
using System.Collections.Generic;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Which PlaceMonuments instances a trace is recording, and which one is running now.
    ///
    /// Eighteen stages share the class name, so a trace has to select by ResourceFolder. Selecting
    /// more than one matters because the folders that run before the placement map — mountain,
    /// canyon, jungle, lake, oasis at orders 11-19 — are the only ones a port can attack at all, and
    /// capturing them one boot at a time costs a full worldgen run each. MAPX_MONUMENT_FOLDER is
    /// therefore a comma-separated list, and each matched stage writes its own file suffixed with
    /// the stage order.
    ///
    /// The order suffix, not the folder name, because order is what every other artefact in a trace
    /// is keyed by (snapshots/, stages.jsonl) and what the port's --order flag already takes.
    /// </summary>
    internal sealed class StageScope
    {
        private readonly HashSet<string> _folders = new HashSet<string>(StringComparer.Ordinal);

        /// <summary>The order of the stage currently being recorded, or -1 between stages.</summary>
        internal int Order { get; private set; } = -1;

        internal bool Active => Order >= 0;

        internal StageScope(string spec, string fallback)
        {
            if (string.IsNullOrEmpty(spec)) spec = fallback;
            foreach (var folder in spec.Split(','))
                if (folder.Trim().Length > 0) _folders.Add(folder.Trim());
        }

        internal string Describe() => string.Join(", ", new List<string>(_folders).ToArray());

        internal bool Wants(string folder) => _folders.Contains(folder);

        /// <summary>
        /// True when any folder in a stage's <c>ResourceFolder</c> is wanted.
        ///
        /// The field is itself a comma-separated list on one instance — Main Monuments is
        /// "monument/xlarge,monument/large,monument/medium,monument/small" — so a whole-string
        /// compare can never match it. That is why no trace has ever carried a draw stream for
        /// order 43, the most expensive PlaceMonuments instance in the run.
        /// </summary>
        internal bool WantsAny(string resourceFolder)
        {
            if (resourceFolder == null) return false;
            foreach (var folder in resourceFolder.Split(','))
                if (_folders.Contains(folder.Trim())) return true;
            return false;
        }

        /// <summary>True when this stage is one of the wanted instances, which starts a recording.</summary>
        internal bool Enter(string stage, object component, int order)
        {
            if (stage != "PlaceMonuments") return false;
            var field = AccessTools.Field(component?.GetType(), "ResourceFolder");
            if (!(field?.GetValue(component) is string folder) || !WantsAny(folder)) return false;
            Order = order;
            return true;
        }

        /// <summary>
        /// True when a recording was in progress, and yields the order it was recording. Clears the
        /// scope either way, so a nested or repeated stage cannot leave it latched on.
        /// </summary>
        internal bool Leave(string stage, out int order)
        {
            order = Order;
            if (stage != "PlaceMonuments" || Order < 0) return false;
            Order = -1;
            return true;
        }

        /// <summary>
        /// The per-stage file name: "monument-draws" at order 13 becomes "monument-draws-013.bin".
        /// A port reading an older single-stage trace falls back to the unsuffixed name.
        /// </summary>
        internal static string FileName(string stem, int order) => stem + "-" + order.ToString("D3") + ".bin";
    }
}
