using System;
using System.Collections.Generic;
using System.IO;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// An oracle for MeshCollider.Raycast — PhysX, statically linked and unreachable through the
    /// icall table. The port writes designed meshes and casts; this answers them in-game.
    ///
    /// MAPX_RAYCAST_TRACE=&lt;path to ray-in.bin&gt;, little-endian:
    ///   int32 meshes; per mesh: int32 nv, float3 * nv, int32 ni, int32 * ni
    ///   then casts to EOF, 72 bytes each: int32 mesh, float3 position, float4 rotation,
    ///   float3 scale, float3 origin, float3 direction, float maxDistance
    /// Writes ray-out.bin, 73 bytes per cast: byte hit, float distance, float3 point,
    /// int32 triangleIndex, float3 barycentric, then the Transform readback PhysX was posed from:
    /// float3 position, float4 rotation, float3 lossyScale.
    /// </summary>
    internal static class RaycastTrace
    {
        private static bool _done;

        internal static void Run()
        {
            if (_done) return;
            var path = Environment.GetEnvironmentVariable("MAPX_RAYCAST_TRACE");
            if (string.IsNullOrEmpty(path)) return;
            _done = true;

            try
            {
                var input = new BinaryReader(new MemoryStream(File.ReadAllBytes(path)));
                var colliders = new List<MeshCollider>();
                var meshes = input.ReadInt32();
                for (var m = 0; m < meshes; m++)
                {
                    var vertices = new Vector3[input.ReadInt32()];
                    for (var i = 0; i < vertices.Length; i++) vertices[i] = V3(input);
                    var indices = new int[input.ReadInt32()];
                    for (var i = 0; i < indices.Length; i++) indices[i] = input.ReadInt32();
                    var mesh = new Mesh { indexFormat = UnityEngine.Rendering.IndexFormat.UInt32 };
                    mesh.vertices = vertices;
                    mesh.triangles = indices;
                    mesh.RecalculateBounds();
                    var go = new GameObject("mapx-raycast-oracle-" + m);
                    var collider = go.AddComponent<MeshCollider>();
                    collider.sharedMesh = mesh;
                    colliders.Add(collider);
                }

                var output = new MemoryStream();
                var w = new BinaryWriter(output);
                var count = 0;
                while (input.BaseStream.Position + 72 <= input.BaseStream.Length)
                {
                    var collider = colliders[input.ReadInt32()];
                    var t = collider.transform;
                    t.position = V3(input);
                    t.rotation = new Quaternion(input.ReadSingle(), input.ReadSingle(), input.ReadSingle(), input.ReadSingle());
                    t.localScale = V3(input);
                    Physics.SyncTransforms();
                    var origin = V3(input);
                    var direction = V3(input);
                    var max = input.ReadSingle();

                    var hit = collider.Raycast(new Ray(origin, direction), out var info, max);
                    w.Write(hit ? (byte)1 : (byte)0);
                    w.Write(hit ? info.distance : 0f);
                    W3(w, hit ? info.point : Vector3.zero);
                    w.Write(hit ? info.triangleIndex : -1);
                    W3(w, hit ? info.barycentricCoordinate : Vector3.zero);
                    W3(w, t.position);
                    var q = t.rotation;
                    w.Write(q.x); w.Write(q.y); w.Write(q.z); w.Write(q.w);
                    W3(w, t.lossyScale);
                    count++;
                }

                w.Flush();
                Trace.WriteBytes("ray-out.bin", output.ToArray());
                Trace.Log("raycast oracle: answered " + count + " casts over " + meshes + " meshes");
            }
            catch (Exception ex)
            {
                Trace.Warn("raycast oracle failed — " + ex);
            }
        }

        private static Vector3 V3(BinaryReader r) => new Vector3(r.ReadSingle(), r.ReadSingle(), r.ReadSingle());

        private static void W3(BinaryWriter w, Vector3 v)
        {
            w.Write(v.x); w.Write(v.y); w.Write(v.z);
        }
    }
}
