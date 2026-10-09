using System;
using System.IO;
using HarmonyLib;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Every spawn's rotation at the three points it passes through, as raw IEEE bits:
    ///
    ///   1. the quaternion the placer hands `World.AddPrefab`,
    ///   2. `Quaternion.Euler(rotation.eulerAngles)` — what AddPrefab hands `SpawnPrefab`,
    ///   3. the spawned root Transform's stored `localRotation` and `rotation`.
    ///
    /// PhysX is handed (3), and the port had been using (1): 1 -> 2 is the euler round trip the
    /// port must reproduce, 2 -> 3 whatever the native Instantiate does to a rotation (a normalise,
    /// in some spelling). A 20-object procobj capture cannot pin a one-ulp spelling through
    /// JSON-rounded decimals; every spawn of a run, bit for bit, can.
    ///
    /// Record (little-endian): float4 handed, float4 euler, float4 stored localRotation,
    /// float4 stored rotation, float3 position, byte hasParent. MAPX_SPAWN_ROTATION=1 enables it.
    /// Flushed after ProcessProceduralObjects, by which point every placer has run.
    /// </summary>
    internal static class SpawnRotationTrace
    {
        private static bool _enabled;
        private static bool _flushed;
        private static Quaternion _handed;
        private static Quaternion _euler;
        private static bool _pending;
        private static readonly MemoryStream Buffer = new MemoryStream();
        private static readonly BinaryWriter Writer = new BinaryWriter(Buffer);
        private static int _records;

        internal static void Patch(Harmony harmony)
        {
            if (Environment.GetEnvironmentVariable("MAPX_SPAWN_ROTATION") != "1") return;
            var add = AccessTools.Method(typeof(World), "AddPrefab");
            var spawn = AccessTools.Method(typeof(World), "SpawnPrefab");
            var track = AccessTools.Method(typeof(World), "TrackSpawnedPrefab");
            if (add == null || spawn == null || track == null)
            {
                Trace.Warn("spawn rotation: World.AddPrefab/SpawnPrefab/TrackSpawnedPrefab not all found");
                return;
            }
            harmony.Patch(add, new HarmonyMethod(AccessTools.Method(typeof(SpawnRotationTrace), nameof(AddPrefix))));
            harmony.Patch(spawn, new HarmonyMethod(AccessTools.Method(typeof(SpawnRotationTrace), nameof(SpawnPrefix))));
            harmony.Patch(track, null, new HarmonyMethod(AccessTools.Method(typeof(SpawnRotationTrace), nameof(TrackPostfix))));
            _enabled = true;
            Trace.Log("spawn rotation: enabled");
        }

        private static void AddPrefix(Quaternion rotation) => _handed = rotation;

        private static void SpawnPrefix(Quaternion rotation)
        {
            _euler = rotation;
            _pending = true;
        }

        private static void TrackPostfix(GameObject instance)
        {
            if (!_enabled || !_pending || instance == null) return;
            _pending = false;
            var t = instance.transform;
            Quat(_handed);
            Quat(_euler);
            Quat(t.localRotation);
            Quat(t.rotation);
            var p = t.position;
            Writer.Write(p.x); Writer.Write(p.y); Writer.Write(p.z);
            Writer.Write(t.parent != null ? (byte)1 : (byte)0);
            _records++;
        }

        private static void Quat(Quaternion q)
        {
            Writer.Write(q.x); Writer.Write(q.y); Writer.Write(q.z); Writer.Write(q.w);
        }

        internal static void StageFinished(string stageName)
        {
            if (!_enabled || _flushed || stageName != "ProcessProceduralObjects" || _records == 0) return;
            _flushed = true;
            Writer.Flush();
            Trace.WriteBytes("spawn-rotations.bin", Buffer.ToArray());
            Trace.Log("spawn rotation: wrote " + _records + " records");
        }
    }
}
