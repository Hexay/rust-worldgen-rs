using System;
using System.IO;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// An oracle for the Quaternion members the port reproduces, evaluated in-game on designed inputs.
    ///
    /// MAPX_QUAT_TRACE=&lt;path to quat-in.bin&gt; — 36 bytes per record: int32 op, float4 a, float4 b.
    ///   0 LookRotation(a.xyz, b.xyz)   1 a * b   2 Euler(a.xyz)   3 a.eulerAngles   4 a * b.xyz
    ///   5 Vector3.Slerp(a.xyz, b.xyz, a.w)   6 (b.xyz - a.xyz).normalized
    ///   7 PathInterpolator { a.xyz, mid, b.xyz }.RecalculateTangents() -> Tangents[1]
    /// Writes quat-out.bin, float4 per record (xyz results leave w zero).
    /// </summary>
    internal static class QuatTrace
    {
        private static bool _done;

        internal static void Run()
        {
            if (_done) return;
            var path = Environment.GetEnvironmentVariable("MAPX_QUAT_TRACE");
            if (string.IsNullOrEmpty(path)) return;
            _done = true;

            try
            {
                var input = File.ReadAllBytes(path);
                var count = input.Length / 36;
                var output = new MemoryStream();
                var w = new BinaryWriter(output);
                for (var i = 0; i < count; i++)
                {
                    var at = i * 36;
                    var op = BitConverter.ToInt32(input, at);
                    var a = new Quaternion(F(input, at + 4), F(input, at + 8), F(input, at + 12), F(input, at + 16));
                    var b = new Quaternion(F(input, at + 20), F(input, at + 24), F(input, at + 28), F(input, at + 32));
                    var av = new Vector3(a.x, a.y, a.z);
                    var bv = new Vector3(b.x, b.y, b.z);
                    Quaternion q;
                    switch (op)
                    {
                        case 0: q = Quaternion.LookRotation(av, bv); break;
                        case 1: q = a * b; break;
                        case 2: q = Quaternion.Euler(av); break;
                        case 3: { var e = a.eulerAngles; q = new Quaternion(e.x, e.y, e.z, 0f); break; }
                        case 4: { var v = a * bv; q = new Quaternion(v.x, v.y, v.z, 0f); break; }
                        case 5: { var v = Vector3.Slerp(av, bv, a.w); q = new Quaternion(v.x, v.y, v.z, 0f); break; }
                        case 6: { var v = (bv - av).normalized; q = new Quaternion(v.x, v.y, v.z, 0f); break; }
                        case 7:
                        {
                            var interpolator = new PathInterpolator(new[] { av, (av + bv) * 0.5f, bv });
                            interpolator.RecalculateTangents();
                            var v = interpolator.Tangents[1];
                            q = new Quaternion(v.x, v.y, v.z, 0f);
                            break;
                        }
                        default: q = new Quaternion(float.NaN, float.NaN, float.NaN, float.NaN); break;
                    }
                    w.Write(q.x); w.Write(q.y); w.Write(q.z); w.Write(q.w);
                }
                w.Flush();
                Trace.WriteBytes("quat-out.bin", output.ToArray());
                Trace.Log("quat oracle: answered " + count + " records");
            }
            catch (Exception ex)
            {
                Trace.Warn("quat oracle failed — " + ex);
            }
        }

        private static float F(byte[] bytes, int at) => BitConverter.ToSingle(bytes, at);
    }
}
