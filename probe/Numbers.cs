using System;
using System.Collections.Generic;
using Newtonsoft.Json;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Makes the trace able to record a negative zero.
    ///
    /// Newtonsoft renders a float/double through <c>ToString("R")</c> on the game's
    /// .NET-Framework-era Mono, and "R" drops the sign of a zero: every float fixture under
    /// traces/ was therefore ambiguous at zero, on the captured INPUT side as much as on the
    /// oracle side. See docs/history/PORT-STATUS.md §D.2 — two GenerateDungeonBase segments differ only in
    /// the sign of a rotation component and no capture could arbitrate them.
    ///
    /// Nothing else about the rendering changes: every value that is not a negative zero is
    /// handed straight back to the writer, so NaN, the infinities and ordinary negatives keep
    /// whatever the writer's FloatFormatHandling says. <see cref="SelfTest"/> enforces exactly
    /// that at load, by diffing against the unconverted rendering.
    /// </summary>
    internal sealed class NegativeZeroConverter : JsonConverter
    {
        /// <summary>The one text a negative zero is ever written as. JSON has no other spelling.</summary>
        private const string NegativeZero = "-0.0";

        public override bool CanConvert(Type objectType)
            => objectType == typeof(float) || objectType == typeof(double);

        // Nothing here changes how a number is READ; the reader already parses "-0.0" correctly.
        public override bool CanRead => false;

        public override object ReadJson(JsonReader reader, Type objectType, object existingValue,
            JsonSerializer serializer) => throw new NotSupportedException();

        public override void WriteJson(JsonWriter writer, object value, JsonSerializer serializer)
        {
            if (value is float f)
            {
                if (IsNegativeZero(f)) writer.WriteRawValue(NegativeZero);
                else writer.WriteValue(f);
                return;
            }

            if (value is double d)
            {
                if (IsNegativeZero(d)) writer.WriteRawValue(NegativeZero);
                else writer.WriteValue(d);
                return;
            }

            writer.WriteValue(value);
        }

        /// <summary>
        /// Bits, not <c>float.IsNegative</c>: the latter is absent from the mscorlib this runs
        /// against. Widening a float to double preserves the sign of a zero exactly.
        /// </summary>
        internal static bool IsNegativeZero(double value)
            => value == 0.0 && BitConverter.DoubleToInt64Bits(value) < 0L;
    }

    /// <summary>
    /// The settings every write in <see cref="Trace"/> goes through, plus the load-time proof that
    /// they are installed and do what they claim.
    /// </summary>
    internal static class Numbers
    {
        internal static readonly JsonSerializerSettings Settings = new JsonSerializerSettings
        {
            Converters = new List<JsonConverter> { new NegativeZeroConverter() }
        };

        /// <summary>The self-test payload, also written into every run directory as proof.</summary>
        internal static object Probe() => new
        {
            note = "written by Numbers.SelfTest — the two negZero fields prove this trace's writer records the sign of a zero",
            negZeroFloat = -0.0f,
            posZeroFloat = 0.0f,
            negZeroDouble = -0.0d,
            posZeroDouble = 0.0d,
            ordinaryNegativeFloat = -1.5f,
            ordinaryPositiveFloat = 1.5f,
            integerValuedFloat = 3.0f,
            tinyFloat = float.Epsilon,
            hugeDouble = 1e300d,
            precise = 0.10000000149011612d,
            nan = float.NaN,
            positiveInfinity = float.PositiveInfinity,
            negativeInfinity = float.NegativeInfinity,
            zeroInt = 0,
            negativeInt = -7,
            nullField = (object)null,
        };

        /// <summary>
        /// Fails loudly, by throwing, if the converter is missing or lossy.
        ///
        /// A converter that silently does nothing is the same failure class as a dump that writes
        /// nulls or a trace whose placement graph is absent: structurally complete output that
        /// measures nothing. Three checks, all of which have to hold:
        ///
        ///   1. the source values really are negative zeros, so the payload cannot flatter itself;
        ///   2. each renders as exactly the literal "-0.0", and each positive zero as "0.0";
        ///   3. NOTHING ELSE changes — the converted and unconverted renderings are diffed line by
        ///      line and only the negative-zero lines may differ.
        ///
        /// The round trip is asserted on the TEXT, not by reading it back. Measured against the
        /// server's own Newtonsoft.Json.dll (13.0.0.0) on .NET 8: <c>JsonTextReader</c> parses
        /// "-0.0" to a POSITIVE zero even where <c>double.Parse</c> on the same runtime does not,
        /// so the loss is Newtonsoft's own number scanner, not the framework's. Nor is either the
        /// consumer — worldgen's parser is <c>formats/json.rs</c>, whose scanner ends in Rust's
        /// <c>str::parse::&lt;f64&gt;</c> and preserves the sign. "-0.0" is unambiguous JSON; a
        /// check routed through a reader that cannot represent the answer would fail a correct file.
        /// </summary>
        internal static void SelfTest()
        {
            var payload = Probe();
            var converted = JsonConvert.SerializeObject(payload, Formatting.Indented, Settings);
            var plain = JsonConvert.SerializeObject(payload, Formatting.Indented);

            if (!NegativeZeroConverter.IsNegativeZero(-0.0f) || !NegativeZeroConverter.IsNegativeZero(-0.0d))
                throw Broken("IsNegativeZero does not recognise a negative zero on this runtime", converted);
            if (NegativeZeroConverter.IsNegativeZero(0.0f) || NegativeZeroConverter.IsNegativeZero(0.0d)
                || NegativeZeroConverter.IsNegativeZero(-1.5d))
                throw Broken("IsNegativeZero fires on a value that is not a negative zero", converted);

            foreach (var key in new[] { "negZeroFloat", "negZeroDouble" })
                RequireLiteral(converted, key, "-0.0");
            foreach (var key in new[] { "posZeroFloat", "posZeroDouble" })
                RequireLiteral(converted, key, "0.0");

            var convertedLines = converted.Split('\n');
            var plainLines = plain.Split('\n');
            if (convertedLines.Length != plainLines.Length)
                throw Broken("the converter changed the shape of the document", converted);

            for (var i = 0; i < convertedLines.Length; i++)
            {
                if (convertedLines[i] == plainLines[i]) continue;
                var isNegZeroLine = convertedLines[i].IndexOf("negZero", StringComparison.Ordinal) >= 0;
                if (!isNegZeroLine)
                    throw Broken("the converter changed a value that is not a negative zero:\n  was  "
                        + plainLines[i].Trim() + "\n  now  " + convertedLines[i].Trim(), converted);
            }

            // If the host's Newtonsoft already preserved the sign there would be no diff at all,
            // and this whole file would be dead weight — worth knowing, not worth failing on.
            if (converted == plain)
                Trace.Warn("number format: the host writer already preserved -0.0; the converter is a no-op");
        }

        /// <summary>The literal a key was rendered as, up to the next ',' or line break.</summary>
        private static void RequireLiteral(string json, string key, string expected)
        {
            var needle = "\"" + key + "\": ";
            var at = json.IndexOf(needle, StringComparison.Ordinal);
            if (at < 0) throw Broken("no \"" + key + "\" in the rendering at all", json);

            at += needle.Length;
            var end = at;
            while (end < json.Length && json[end] != ',' && json[end] != '\r' && json[end] != '\n'
                   && json[end] != '}') end++;
            var literal = json.Substring(at, end - at).Trim();

            if (literal != expected)
                throw Broken(key + " rendered as '" + literal + "', expected '" + expected + "'", json);
        }

        private static InvalidOperationException Broken(string what, string rendering)
        {
            var message = "NUMBER FORMAT SELF-TEST FAILED: " + what
                + "\nEvery float in every artefact this run would write is ambiguous at zero. "
                + "Refusing to capture.\nrendering:\n" + rendering;
            UnityEngine.Debug.LogError("[mapx] " + message);
            return new InvalidOperationException(message);
        }
    }
}
