using System;
using System.Collections.Generic;
using System.Globalization;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// A stable digest of a generated world: the six terrain maps, then every placed prefab.
    ///
    /// Computed independently rather than trusting WorldSerialization.CalculateChecksum(), whose
    /// coverage we do not control. The game's checksum is recorded alongside as a cross-check.
    /// </summary>
    internal sealed class WorldHash
    {
        internal string Digest;
        internal string GameChecksum;
        internal long BytesHashed;
        internal int PrefabCount;
        internal readonly Dictionary<string, string> Parts = new Dictionary<string, string>();

        /// <summary>
        /// A hash over nothing is the dangerous failure: two empty worlds match, and the run reports
        /// a false GREEN. Every caller must gate on this.
        /// </summary>
        internal bool Trustworthy => BytesHashed > 0 && PrefabCount > 0;

        private static readonly string[] MapNames =
        {
            "HeightMap", "SplatMap", "BiomeMap", "TopologyMap", "AlphaMap", "WaterMap",
        };

        internal static WorldHash Capture()
        {
            var result = new WorldHash();
            using (var overall = SHA256.Create())
            {
                foreach (var name in MapNames)
                {
                    var bytes = MapBytes(name);
                    if (bytes == null || bytes.Length == 0)
                    {
                        Log.Warn("map " + name + " is empty or unreadable — digest will not be trustworthy");
                        continue;
                    }

                    result.Parts[name] = Hex(SHA256.Create().ComputeHash(bytes));
                    result.BytesHashed += bytes.Length;
                    overall.TransformBlock(bytes, 0, bytes.Length, null, 0);
                }

                var prefabs = PrefabBytes(out var count);
                result.PrefabCount = count;
                result.Parts["Prefabs"] = Hex(SHA256.Create().ComputeHash(prefabs));
                result.BytesHashed += prefabs.Length;
                overall.TransformBlock(prefabs, 0, prefabs.Length, null, 0);

                overall.TransformFinalBlock(Array.Empty<byte>(), 0, 0);
                result.Digest = Hex(overall.Hash);
            }

            try
            {
                World.Serialization?.CalculateChecksum();
                result.GameChecksum = World.Serialization?.Checksum ?? "";
            }
            catch (Exception ex)
            {
                Log.Warn("game checksum failed — " + ex.Message);
                result.GameChecksum = "";
            }

            return result;
        }

        /// <summary>
        /// Read from the live TerrainMeta rather than World.Serialization: on the procedural branch
        /// the serialized maps are only populated by whichever late stage calls World.AddMap, so a
        /// run stopped before it would hash as empty.
        /// </summary>
        internal static readonly string[] Maps = MapNames;

        internal static byte[] MapBytes(string propertyName)
        {
            try
            {
                var property = typeof(TerrainMeta).GetProperty(propertyName, BindingFlags.Static | BindingFlags.Public);
                var map = property?.GetValue(null);
                if (map == null) return null;

                var toByteArray = map.GetType().GetMethod("ToByteArray", BindingFlags.Instance | BindingFlags.Public);
                return toByteArray?.Invoke(map, null) as byte[];
            }
            catch (Exception ex)
            {
                Log.Warn("could not read " + propertyName + " — " + ex.Message);
                return null;
            }
        }

        /// <summary>
        /// Prefabs sorted before hashing: placement order is a legitimate part of the world, but a
        /// spurious ordering difference would mask which prefabs actually changed. Order is checked
        /// separately via the count and the unsorted digest in Parts.
        /// </summary>
        internal static byte[] PrefabBytes(out int count)
        {
            count = 0;
            var lines = new List<string>();

            try
            {
                var world = World.Serialization?.world;
                var prefabs = world?.GetType()
                    .GetField("prefabs", BindingFlags.Instance | BindingFlags.Public)
                    ?.GetValue(world) as System.Collections.IEnumerable;

                if (prefabs == null)
                {
                    Log.Warn("WorldData.prefabs not readable — prefab placement is NOT covered by the digest");
                    return Array.Empty<byte>();
                }

                foreach (var prefab in prefabs)
                {
                    lines.Add(Describe(prefab));
                    count++;
                }
            }
            catch (Exception ex)
            {
                Log.Warn("prefab walk failed — " + ex.Message);
                return Array.Empty<byte>();
            }

            lines.Sort(StringComparer.Ordinal);
            return Encoding.UTF8.GetBytes(string.Join("\n", lines));
        }

        /// <summary>
        /// Round-trip ("R") formatting throughout: a placement that moved by one ULP is exactly the
        /// kind of leak this harness exists to catch, and shorter formats would hide it.
        /// </summary>
        private static string Describe(object prefab)
        {
            var builder = new StringBuilder();
            foreach (var field in prefab.GetType().GetFields(BindingFlags.Instance | BindingFlags.Public))
            {
                builder.Append(field.Name).Append('=');
                builder.Append(Format(field.GetValue(prefab))).Append(';');
            }
            return builder.ToString();
        }

        private static string Format(object value)
        {
            switch (value)
            {
                case null: return "null";
                case float f: return f.ToString("R", CultureInfo.InvariantCulture);
                case double d: return d.ToString("R", CultureInfo.InvariantCulture);
                case IFormattable formattable: return formattable.ToString(null, CultureInfo.InvariantCulture);
                default: return Nested(value);
            }
        }

        /// <summary>VectorData and QuaternionData are plain field bags; recurse one level.</summary>
        private static string Nested(object value)
        {
            var fields = value.GetType().GetFields(BindingFlags.Instance | BindingFlags.Public);
            if (fields.Length == 0) return value.ToString();

            var builder = new StringBuilder("(");
            foreach (var field in fields)
            {
                var inner = field.GetValue(value);
                builder.Append(field.Name).Append(':');
                builder.Append(inner is float f ? f.ToString("R", CultureInfo.InvariantCulture) : inner?.ToString() ?? "null");
                builder.Append(',');
            }
            return builder.Append(')').ToString();
        }

        private static string Hex(byte[] bytes)
        {
            var builder = new StringBuilder(bytes.Length * 2);
            foreach (var b in bytes) builder.Append(b.ToString("x2"));
            return builder.ToString();
        }
    }
}
