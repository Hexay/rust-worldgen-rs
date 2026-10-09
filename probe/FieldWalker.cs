using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Bounded reflection dump of a stage's serialized tuning values.
    ///
    /// Half of Rust's worldgen constants are instance fields set in the Unity scene and half are
    /// class-level statics, so both are dumped. The walk recurses freely through value-like and
    /// plain game types but never follows a UnityEngine.Object reference: the process holds ~700k
    /// live objects and GameObject -> Transform -> children has no natural bottom. Refused types
    /// are recorded rather than dropped — see Trace.NoteUnhandled.
    /// </summary>
    internal static class FieldWalker
    {
        private const int MaxDepth = 6;
        private const int MaxItems = 512;

        /// <summary>
        /// Nodes per top-level dump. A depth cap bounds how DEEP the walk goes and nothing about
        /// how WIDE: 512 items nested six deep is 512^6, which is how World.spawnTimings produced
        /// an 890 MB world.json on the first run. This is the bound that actually holds.
        /// </summary>
        private const int MaxNodes = 20000;

        private static int _nodes;
        private static int _depthLimit = MaxDepth;
        private static int _itemCap = MaxItems;
        private static int _nodeCap = MaxNodes;

        private const BindingFlags Instance =
            BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly;

        private const BindingFlags Static =
            BindingFlags.Static | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly;

        internal static Dictionary<string, object> Instances(object target) =>
            Fields(target?.GetType(), target, Instance, MaxDepth);

        internal static Dictionary<string, object> Statics(Type type) =>
            Fields(type, null, Static, MaxDepth);

        /// <summary>Scalars and one level of nesting. For types that hold asset references.</summary>
        internal static Dictionary<string, object> Shallow(object target) =>
            Fields(target?.GetType(), target, Instance, 1);

        /// <summary>
        /// An explicit depth, for the placement-rule arrays. Those are nested deeper than the
        /// default walk goes, which is the only reason unhandled.txt lists them.
        /// </summary>
        internal static Dictionary<string, object> Deep(object target, int depth) =>
            Fields(target?.GetType(), target, Instance, depth);

        /// <summary>
        /// One protobuf record, in full. Caps are raised because a PathData's node list is the
        /// payload, not incidental — a road spline runs to thousands of points. Newtonsoft cannot
        /// do this job: it serialized ProtoBuf.PathData/PrefabData down to {"ShouldPool":false}.
        /// </summary>
        internal static Dictionary<string, object> Record(object target) =>
            Fields(target?.GetType(), target, Instance, 3, 65536, 500000);

        /// <summary>
        /// Walks the type's own fields and its bases', stopping at the Unity boundary — a
        /// MonoBehaviour's inherited fields are engine plumbing, never generation input.
        /// </summary>
        private static Dictionary<string, object> Fields(Type type, object target, BindingFlags flags, int depthLimit,
            int itemCap = MaxItems, int nodeCap = MaxNodes)
        {
            var result = new Dictionary<string, object>();
            if (type == null) return result;

            _nodes = 0;
            _depthLimit = depthLimit;
            _itemCap = itemCap;
            _nodeCap = nodeCap;

            for (var t = type; t != null && !IsUnity(t); t = t.BaseType)
            {
                foreach (var field in t.GetFields(flags))
                {
                    // const fields are literals and reflect as static. Skipping them dropped
                    // GenerateRoadLayout's RoadWidth/paddings/fades — the port's core constants.
                    if (field.IsLiteral && (flags & BindingFlags.Static) == 0) continue;
                    if (result.ContainsKey(field.Name)) continue;
                    if (field.Name.IndexOf("k__BackingField", StringComparison.Ordinal) >= 0) continue;

                    try
                    {
                        result[field.Name] = Convert(field.GetValue(target), 0, NewSeen());
                    }
                    catch (Exception ex)
                    {
                        result[field.Name] = new Dictionary<string, object> { { "$error", ex.GetType().Name } };
                    }
                }
            }

            return result;
        }

        private static object Convert(object value, int depth, HashSet<object> seen)
        {
            if (value == null) return null;

            var type = value.GetType();

            if (++_nodes > _nodeCap)
            {
                Trace.NoteUnhandled(type.FullName + "  (node budget)");
                return new Dictionary<string, object> { { "$budget", type.FullName } };
            }

            if (type.IsPrimitive || value is string || value is decimal) return value;
            if (type.IsEnum) return value.ToString();

            // Stubbed, not followed. .name is the one useful identifier available without
            // touching the asset database.
            if (value is UnityEngine.Object unityObject)
            {
                return new Dictionary<string, object>
                {
                    { "$ref", type.FullName },
                    { "name", SafeName(unityObject) },
                };
            }

            if (value is AnimationCurve curve) return Curve(curve);
            var known = KnownStruct(value, type);
            if (known != null) return known;

            if (value is Type asType) return new Dictionary<string, object> { { "$type", asType.FullName } };
            if (value is Delegate) return new Dictionary<string, object> { { "$delegate", type.FullName } };

            if (depth >= _depthLimit)
            {
                Trace.NoteUnhandled(type.FullName + "  (depth cap)");
                return new Dictionary<string, object> { { "$depth", type.FullName } };
            }

            if (value is IDictionary dictionary) return DictionaryOf(dictionary, depth, seen);
            if (value is IEnumerable enumerable) return ListOf(enumerable, depth, seen);

            // Remaining Unity types are engine internals; remaining game types are worth opening.
            if (IsUnity(type))
            {
                Trace.NoteUnhandled(type.FullName);
                return new Dictionary<string, object> { { "$unhandled", type.FullName } };
            }

            if (!type.IsValueType)
            {
                if (seen.Contains(value)) return new Dictionary<string, object> { { "$cycle", type.FullName } };
                seen.Add(value);
            }

            var nested = new Dictionary<string, object>();
            for (var t = type; t != null && !IsUnity(t); t = t.BaseType)
            {
                foreach (var field in t.GetFields(Instance))
                {
                    if (field.IsLiteral || nested.ContainsKey(field.Name)) continue;
                    if (field.Name.IndexOf("k__BackingField", StringComparison.Ordinal) >= 0) continue;

                    try { nested[field.Name] = Convert(field.GetValue(value), depth + 1, seen); }
                    catch (Exception ex) { nested[field.Name] = new Dictionary<string, object> { { "$error", ex.GetType().Name } }; }
                }
            }

            return nested;
        }

        private static object ListOf(IEnumerable source, int depth, HashSet<object> seen)
        {
            var items = new List<object>();
            var truncated = false;

            foreach (var item in source)
            {
                if (items.Count >= _itemCap) { truncated = true; break; }
                items.Add(Convert(item, depth + 1, seen));
            }

            if (!truncated) return items;
            return new Dictionary<string, object> { { "$truncatedAt", _itemCap }, { "items", items } };
        }

        private static object DictionaryOf(IDictionary source, int depth, HashSet<object> seen)
        {
            var result = new Dictionary<string, object>();
            foreach (DictionaryEntry entry in source)
            {
                if (result.Count >= _itemCap) break;
                result[System.Convert.ToString(entry.Key)] = Convert(entry.Value, depth + 1, seen);
            }
            return result;
        }

        private static object Curve(AnimationCurve curve)
        {
            var keys = new List<object>();
            foreach (var key in curve.keys)
                keys.Add(new Dictionary<string, object>
                {
                    { "time", key.time }, { "value", key.value },
                    { "inTangent", key.inTangent }, { "outTangent", key.outTangent },
                    { "inWeight", key.inWeight }, { "outWeight", key.outWeight },
                    { "weightedMode", key.weightedMode.ToString() },
                });

            return new Dictionary<string, object>
            {
                { "$curve", keys },
                { "preWrapMode", curve.preWrapMode.ToString() },
                { "postWrapMode", curve.postWrapMode.ToString() },
            };
        }

        private static object KnownStruct(object value, Type type)
        {
            switch (value)
            {
                case Vector2 v: return new float[] { v.x, v.y };
                case Vector3 v: return new float[] { v.x, v.y, v.z };
                case Vector4 v: return new float[] { v.x, v.y, v.z, v.w };
                case Quaternion q: return new float[] { q.x, q.y, q.z, q.w };
                case Vector2Int v: return new int[] { v.x, v.y };
                case Vector3Int v: return new int[] { v.x, v.y, v.z };
                case Color c: return new float[] { c.r, c.g, c.b, c.a };
                case Color32 c: return new int[] { c.r, c.g, c.b, c.a };
                case LayerMask m: return m.value;
                case Bounds b:
                    return new Dictionary<string, object>
                        { { "center", new float[] { b.center.x, b.center.y, b.center.z } },
                          { "size", new float[] { b.size.x, b.size.y, b.size.z } } };
                case Rect r: return new float[] { r.x, r.y, r.width, r.height };
                default: return null;
            }
        }

        private static string SafeName(UnityEngine.Object target)
        {
            // Accessing .name on a destroyed or off-main-thread object throws.
            try { return target.name; } catch { return "<unreadable>"; }
        }

        private static bool IsUnity(Type type) =>
            type.Namespace != null && type.Namespace.StartsWith("UnityEngine", StringComparison.Ordinal);

        private static HashSet<object> NewSeen() => new HashSet<object>(ReferenceComparer.Default);

        private sealed class ReferenceComparer : IEqualityComparer<object>
        {
            internal static readonly ReferenceComparer Default = new ReferenceComparer();
            public new bool Equals(object a, object b) => ReferenceEquals(a, b);
            public int GetHashCode(object obj) => System.Runtime.CompilerServices.RuntimeHelpers.GetHashCode(obj);
        }
    }
}
