using System;
using System.IO;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// An oracle for Vector3.Slerp, which is an InternalCall into the native player and so cannot
    /// be decompiled or inferred. Rather than guess at Unity's C++, the port writes the exact
    /// (from, to, t) triples it needs answered and this evaluates them in-game.
    ///
    /// MAPX_SLERP_TRACE=&lt;path to slerp-in.bin&gt; — 7 float32 per record (from, to, t).
    /// Writes slerp-out.bin, 3 float32 per record.
    /// </summary>
    internal static class SlerpTrace
    {
        private static bool _done;

        internal static void Run()
        {
            if (_done) return;
            var path = Environment.GetEnvironmentVariable("MAPX_SLERP_TRACE");
            if (string.IsNullOrEmpty(path)) return;
            _done = true;

            try
            {
                var input = File.ReadAllBytes(path);
                var count = input.Length / 28;
                var output = new byte[count * 12];

                for (var i = 0; i < count; i++)
                {
                    var at = i * 28;
                    var from = new Vector3(F(input, at), F(input, at + 4), F(input, at + 8));
                    var to = new Vector3(F(input, at + 12), F(input, at + 16), F(input, at + 20));
                    var result = Vector3.Slerp(from, to, F(input, at + 24));

                    Buffer.BlockCopy(BitConverter.GetBytes(result.x), 0, output, i * 12, 4);
                    Buffer.BlockCopy(BitConverter.GetBytes(result.y), 0, output, i * 12 + 4, 4);
                    Buffer.BlockCopy(BitConverter.GetBytes(result.z), 0, output, i * 12 + 8, 4);
                }

                Trace.WriteBytes("slerp-out.bin", output);
                Trace.Log("slerp oracle: answered " + count + " triples");
            }
            catch (Exception ex)
            {
                Trace.Warn("slerp oracle failed — " + ex.Message);
            }
        }

        private static float F(byte[] bytes, int at) => BitConverter.ToSingle(bytes, at);
    }
}
