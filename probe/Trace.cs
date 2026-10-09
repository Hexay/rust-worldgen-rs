using System;
using System.Collections.Generic;
using System.IO;
using Newtonsoft.Json;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Output sink. Everything the probe learns lands under
    /// HarmonyMods/mapx-trace/&lt;size&gt;-&lt;seed&gt;/ as JSON.
    ///
    /// Stage records stream to stages.jsonl as they happen and are re-emitted as a stages.json
    /// array at the end: a crash mid-generation still leaves every stage observed so far, which
    /// a single array written at the end would not.
    /// </summary>
    internal static class Trace
    {
        private static string _root;
        private static string _runDir;
        private static StreamWriter _stages;
        private static bool _finished;
        private static readonly object Gate = new object();
        private static readonly List<string> Unhandled = new List<string>();

        internal static string RunDir => _runDir;

        /// <summary>
        /// Throws if <see cref="Numbers.SelfTest"/> fails. Deliberately fatal to the load: a probe
        /// whose writer cannot record the sign of a zero produces artefacts that look complete and
        /// cannot arbitrate a sign-of-zero difference, which is exactly the ambiguity this exists
        /// to remove. No trace at all is a louder result than a subtly wrong one.
        /// </summary>
        internal static void Init(string modDirectory)
        {
            Numbers.SelfTest();
            Log("number format self-test passed — -0.0 is recorded distinctly from 0.0");

            _root = Path.Combine(modDirectory, "mapx-trace");
            Directory.CreateDirectory(_root);
        }

        /// <summary>
        /// Resolved lazily on first stage rather than at load: World.Seed/Size are not set until
        /// WorldSetup runs, which is after Harmony has already loaded us.
        /// </summary>
        private static void EnsureRunDir()
        {
            if (_runDir != null) return;

            // MAPX_RUN_NAME isolates concurrent captures, and the staging directory is chosen HERE
            // rather than by probe-run.ps1 — which is why giving a run a distinct -Name did NOT
            // separate it. Two sessions capturing the same size and seed shared one directory and
            // each wiped it at start: on 2026-09-02 that destroyed a 41-boundary capture in flight
            // and came within a file lock of destroying another session's.
            //
            // Unset falls back to size-seed, so a probe built from a branch that does not set it,
            // or a script that does not know about it, keeps exactly the old layout.
            var name = Environment.GetEnvironmentVariable("MAPX_RUN_NAME");
            if (!string.IsNullOrEmpty(name))
            {
                // One path segment only: the value reaches this from an environment variable and is
                // joined onto the output root.
                name = name.Replace('/', '_').Replace('\\', '_').Replace("..", "_");
            }
            else
            {
                name = "unknown";
                try { name = World.Size + "-" + World.Seed; } catch { }
            }

            _runDir = Path.Combine(_root, name);
            Directory.CreateDirectory(_runDir);
            // FileShare.Read: Finish() reads this file back, and the default (no sharing) makes
            // that a sharing violation while the writer is still open.
            var stream = new FileStream(Path.Combine(_runDir, "stages.jsonl"),
                FileMode.Create, FileAccess.Write, FileShare.Read);
            _stages = new StreamWriter(stream) { AutoFlush = true };
            Log("run directory " + _runDir);

            // Proof in the trace itself, not just in a log line the collector throws away: a
            // consumer can grep this one file to know whether the capture's zeros are signed.
            File.WriteAllText(Path.Combine(_runDir, "number-format.json"),
                JsonConvert.SerializeObject(Numbers.Probe(), Formatting.Indented, Numbers.Settings));
        }

        internal static void Stage(object record)
        {
            lock (Gate)
            {
                EnsureRunDir();
                _stages.WriteLine(JsonConvert.SerializeObject(record, Formatting.None, Numbers.Settings));
            }
        }

        internal static void WriteJson(string fileName, object payload)
        {
            lock (Gate)
            {
                EnsureRunDir();
                // Streamed, not SerializeObject. The monument dump rewrites its whole accumulated
                // set after every monument stage; with rule arrays on, the single string it used to
                // build could not be allocated past ~55 prefabs and the run died of OutOfMemory in
                // StringBuilder.ToString — which is what made MONUMENT_RULES=1 unusable at any size.
                var serializer = JsonSerializer.Create(Numbers.Settings);
                serializer.Formatting = Formatting.Indented;
                using (var stream = File.Create(Path.Combine(_runDir, fileName)))
                using (var text = new StreamWriter(stream))
                using (var writer = new JsonTextWriter(text))
                {
                    serializer.Serialize(writer, payload);
                }
                Log("wrote " + fileName);
            }
        }

        internal static void WriteBytes(string relativePath, byte[] data)
        {
            lock (Gate)
            {
                EnsureRunDir();
                var path = Path.Combine(_runDir, relativePath);
                Directory.CreateDirectory(Path.GetDirectoryName(path));
                File.WriteAllBytes(path, data);
            }
        }

        /// <summary>Types the field walker refused. Tells the next run what it must reach into.</summary>
        internal static void NoteUnhandled(string typeName)
        {
            lock (Gate) { if (!Unhandled.Contains(typeName)) Unhandled.Add(typeName); }
        }

        /// <summary>Converts the streamed jsonl into the stages.json array and flushes the ledger.</summary>
        internal static void Finish()
        {
            lock (Gate)
            {
                if (_runDir == null) { Log("nothing traced — worldgen never ran (cached map?)"); return; }
                if (_finished) return;
                _finished = true;

                _stages?.Flush();

                var jsonl = Path.Combine(_runDir, "stages.jsonl");
                if (File.Exists(jsonl))
                {
                    var records = new List<string>();
                    // FileShare.ReadWrite, not File.ReadAllLines: the writer above still holds the
                    // file open for Write, and a reader must permit that access or the open fails.
                    using (var stream = new FileStream(jsonl, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                    using (var reader = new StreamReader(stream))
                    {
                        string line;
                        while ((line = reader.ReadLine()) != null)
                            if (!string.IsNullOrWhiteSpace(line))
                                records.Add(line);
                    }

                    // Spliced as text rather than deserialised and re-serialised. A round trip
                    // through the object model re-formats every number, which is how the sign of a
                    // zero got lost in the first place; the lines are already valid JSON values.
                    File.WriteAllText(Path.Combine(_runDir, "stages.json"),
                        "[\n" + string.Join(",\n", records.ToArray()) + "\n]\n");
                    Log("wrote stages.json (" + records.Count + " stages)");
                }

                Unhandled.Sort(StringComparer.Ordinal);
                File.WriteAllLines(Path.Combine(_runDir, "unhandled.txt"), Unhandled);
                Log("wrote unhandled.txt (" + Unhandled.Count + " types)");
            }
        }

        internal static void Close()
        {
            lock (Gate) { _stages?.Dispose(); _stages = null; }
        }

        internal static void Log(string message) => UnityEngine.Debug.Log("[mapx] " + message);
        internal static void Warn(string message) => UnityEngine.Debug.LogWarning("[mapx] " + message);
    }
}
