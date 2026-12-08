using System;
using System.Collections.Generic;
using System.Reflection;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The old GetDistanceInfo, rebuilt from the game's own SqrDistance calls — see
    /// MonumentScoreTrace for why the score stream still needs it on 27148878.
    /// </summary>
    internal static partial class MonumentScoreTrace
    {
        private static FieldInfo _spawnPrefab, _spawnPos, _spawnRot, _spawnScale, _spawnDungeon, _spawnDungeonPos;
        private static FieldInfo _pathMonuments, _pathEntrances;

        private static bool BindDistanceFields(Type spawnInfo)
        {
            _spawnPrefab = AccessTools.Field(spawnInfo, "prefab");
            _spawnPos = AccessTools.Field(spawnInfo, "position");
            _spawnRot = AccessTools.Field(spawnInfo, "rotation");
            _spawnScale = AccessTools.Field(spawnInfo, "scale");
            _spawnDungeon = AccessTools.Field(spawnInfo, "dungeonEntrance");
            _spawnDungeonPos = AccessTools.Field(spawnInfo, "dungeonEntrancePos");
            _pathMonuments = AccessTools.Field(typeof(TerrainPath), "Monuments");
            _pathEntrances = AccessTools.Field(typeof(TerrainPath), "DungeonGridEntrances");
            return _spawnPrefab != null && _spawnPos != null && _spawnRot != null && _spawnScale != null &&
                   _spawnDungeon != null && _spawnDungeonPos != null && _pathMonuments != null && _pathEntrances != null;
        }

        /// <summary>The old GetDistanceInfo minima, squared, over the same sets.</summary>
        private static void Distances(Vector3 pos, Quaternion rot, Vector3 scale, Vector3 dungeonPos,
            out float same, out float different, out float dungeon)
        {
            same = different = dungeon = float.MaxValue;
            var obb = new OBB(pos, scale, rot, _prefab.Component.Bounds);
            if (_spawns != null)
            {
                foreach (var spawn in _spawns)
                {
                    var other = (Prefab<MonumentInfo>)_spawnPrefab.GetValue(spawn);
                    var d = new OBB((Vector3)_spawnPos.GetValue(spawn), (Vector3)_spawnScale.GetValue(spawn),
                        (Quaternion)_spawnRot.GetValue(spawn), other.Component.Bounds).SqrDistance(obb);
                    if (other.Folder == _prefab.Folder) same = Mathf.Min(same, d);
                    else different = Mathf.Min(different, d);
                    if ((bool)_spawnDungeon.GetValue(spawn))
                        dungeon = Mathf.Min(dungeon, ((Vector3)_spawnDungeonPos.GetValue(spawn) - dungeonPos).sqrMagnitude);
                }
            }
            var path = TerrainMeta.Path;
            if (path == null) return;
            foreach (var monument in (List<MonumentInfo>)_pathMonuments.GetValue(path))
                different = Mathf.Min(different, monument.SqrDistance(obb));
            foreach (var entrance in (List<DungeonGridInfo>)_pathEntrances.GetValue(path))
                dungeon = Mathf.Min(dungeon, entrance.SqrDistance(dungeonPos));
        }

        private static float Root(float sqr) => sqr == float.MaxValue ? sqr : Mathf.Sqrt(sqr);
    }
}
