using System.Collections;
using System.Collections.Generic;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// TerrainMeta.Path.DungeonGridBlockers, new on 27148878: GenerateDungeonGrid sets
    /// costmap = int.MaxValue on every cell whose OBB a blocker's GetBounds() intersects in 2D,
    /// unless the cell is near an entrance (monuments-dungeon.md §6). Read in the stage's prefix,
    /// because DungeonGridBlocker.Awake appends — the stage's own spawns would otherwise leak in.
    /// Each record carries the inputs of `new OBB(position, lossyScale, rotation, bounds)`.
    /// </summary>
    internal static partial class DungeonDump
    {
        private static List<object> _gridBlockers;

        private static List<object> GridBlockers()
        {
            var path = TerrainMeta.Path;
            var list = path == null ? null : AccessTools.Field(typeof(TerrainPath), "DungeonGridBlockers")?.GetValue(path) as IEnumerable;
            if (list == null)
            {
                Trace.Warn("dungeon dump: TerrainPath.DungeonGridBlockers not readable — blocked cells are NOT in dungeon.json");
                return null;
            }

            var result = new List<object>();
            foreach (DungeonGridBlocker blocker in list)
            {
                if (blocker == null) continue;
                result.Add(new Dictionary<string, object>
                {
                    { "name", blocker.name },
                    { "position", PrefabRules.V(blocker.transform.position) },
                    { "rotation", PrefabRules.Q(blocker.transform.rotation) },
                    { "lossyScale", PrefabRules.V(blocker.transform.lossyScale) },
                    { "boundsCenter", PrefabRules.V(blocker.bounds.center) },
                    { "boundsSize", PrefabRules.V(blocker.bounds.size) },
                });
            }
            Trace.Log("dungeon dump: " + result.Count + " DungeonGridBlocker(s) before GenerateDungeonGrid");
            return result;
        }
    }
}
