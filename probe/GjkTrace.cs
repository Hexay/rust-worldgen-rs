using System;
using System.IO;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// An oracle for OBB.SqrDistance, which forwards to a Burst-compiled GJK and so cannot be
    /// decompiled from the managed assemblies. Rather than guess at the native code, the port
    /// writes the exact box pairs it needs answered and this evaluates them in-game.
    ///
    /// MAPX_GJK_TRACE=&lt;path to gjk-in.bin&gt; — 32 float32 per record, two boxes of
    /// (position, scale, rotation xyzw, bounds.center, bounds.extents). The constructor arguments
    /// are fed rather than a reconstructed OBB, so port and game build the box identically.
    /// Writes gjk-out.bin, 1 float32 per record.
    /// </summary>
    internal static class GjkTrace
    {
        private const int RecordBytes = 128;

        private static bool _done;

        internal static void Run()
        {
            if (_done) return;
            var path = Environment.GetEnvironmentVariable("MAPX_GJK_TRACE");
            if (string.IsNullOrEmpty(path)) return;
            _done = true;

            try
            {
                var input = File.ReadAllBytes(path);
                var count = input.Length / RecordBytes;
                var output = new byte[count * 4];

                for (var i = 0; i < count; i++)
                {
                    var at = i * RecordBytes;
                    var a = Box(input, at);
                    var b = Box(input, at + RecordBytes / 2);

                    Buffer.BlockCopy(BitConverter.GetBytes(a.SqrDistance(b)), 0, output, i * 4, 4);
                }

                Trace.WriteBytes("gjk-out.bin", output);
                Trace.Log("gjk oracle: answered " + count + " pairs");
            }
            catch (Exception ex)
            {
                Trace.Warn("gjk oracle failed — " + ex.Message);
            }
        }

        private static OBB Box(byte[] bytes, int at)
        {
            // extents is assigned, not passed: the Bounds(center, size) constructor halves size,
            // and the record carries extents as OBB itself reads them.
            var bounds = new Bounds();
            bounds.center = new Vector3(F(bytes, at + 40), F(bytes, at + 44), F(bytes, at + 48));
            bounds.extents = new Vector3(F(bytes, at + 52), F(bytes, at + 56), F(bytes, at + 60));

            return new OBB(
                new Vector3(F(bytes, at), F(bytes, at + 4), F(bytes, at + 8)),
                new Vector3(F(bytes, at + 12), F(bytes, at + 16), F(bytes, at + 20)),
                new Quaternion(F(bytes, at + 24), F(bytes, at + 28), F(bytes, at + 32), F(bytes, at + 36)),
                bounds);
        }

        private static float F(byte[] bytes, int at) => BitConverter.ToSingle(bytes, at);
    }
}
