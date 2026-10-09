using System;
using System.IO;
using System.Text;

namespace MapExplorer.Rerun
{
    /// <summary>Line-buffered log next to the server root, mirrored to the server log.</summary>
    internal static class Log
    {
        private static StreamWriter _writer;
        private static readonly object Gate = new object();

        internal static string Directory { get; private set; }

        internal static void Init(string directory)
        {
            Directory = directory;
            System.IO.Directory.CreateDirectory(directory);
            _writer = new StreamWriter(Path.Combine(directory, "rerun.log"), append: false, Encoding.UTF8)
            {
                AutoFlush = true,
            };
        }

        internal static void Info(string message) => Write("rerun", message);

        internal static void Warn(string message) => Write("rerun WARN", message);

        /// <summary>Machine-readable result line; scripts/rerun.ps1 parses these.</summary>
        internal static void Result(string message) => Write("rerun RESULT", message);

        private static void Write(string tag, string message)
        {
            var line = "[" + tag + "] " + message;
            try { UnityEngine.Debug.Log(line); } catch { }

            lock (Gate)
            {
                try { _writer?.WriteLine(line); } catch { }
            }
        }

        internal static void Close()
        {
            lock (Gate)
            {
                try { _writer?.Dispose(); } catch { }
                _writer = null;
            }
        }
    }
}
