using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.CompilerServices;
using HarmonyLib;
using Newtonsoft.Json.Linq;
using UnityEngine;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// The one place the probe changes what it measures: MAPX_OVERRIDES names a mapx-overrides/1
    /// file (format: docs/guides/CUSTOM-CAPTURES.md) whose values are set
    /// on stage instances before their fields are captured, on prefab components as they load, and
    /// on statics after a named method. Every write is logged to overrides-applied.json, and
    /// world.json carries `custom: true`, so such a trace can never pass for a vanilla one.
    /// </summary>
    internal static class Overrides
    {
        internal const string Format = "mapx-overrides/1";

        private sealed class Rule
        {
            internal string Section;
            internal int Index;
            internal string Type;
            internal JObject Where;
            internal string Path;
            internal string Component;
            internal Type ComponentType;
            internal string After;
            internal JObject Set;
            internal int Hits;
        }

        private static readonly object Gate = new object();
        private static readonly List<Rule> Rules = new List<Rule>();
        private static readonly List<object> Applied = new List<object>();
        private static readonly HashSet<string> Seen = new HashSet<string>();
        private static string _text;
        private static string _source;
        private static bool _dirty;
        private static bool _flushed;

        internal static bool Active => _text != null;

        internal static void Patch(Harmony harmony)
        {
            var path = Environment.GetEnvironmentVariable("MAPX_OVERRIDES");
            if (string.IsNullOrEmpty(path)) return;
            var text = File.ReadAllText(path);
            var root = JObject.Parse(text);
            if ((string)root["format"] != Format) throw new InvalidDataException("overrides: format must be " + Format);

            Parse(root, "stages", (r, j) => { r.Type = Required(j, "type"); r.Where = j["where"] as JObject; });
            Parse(root, "prefabs", (r, j) => { r.Path = Required(j, "path").ToLowerInvariant(); r.Component = Required(j, "component"); });
            Parse(root, "statics", (r, j) => { r.After = Required(j, "after"); r.Type = Required(j, "type"); });

            if (Rules.Any(r => r.Section == "prefabs"))
            {
                var fs = AccessTools.TypeByName("FileSystem");
                var loadPrefabs = fs == null ? null : AccessTools.Method(fs, "LoadPrefabs", new[] { typeof(string) });
                if (loadPrefabs == null) throw new MissingMethodException("overrides: FileSystem.LoadPrefabs(string)");
                harmony.Patch(loadPrefabs, postfix: new HarmonyMethod(Self(nameof(LoadPrefabsPostfix))));
                var find = AccessTools.Method(typeof(GameManager), "FindPrefab", new[] { typeof(string) });
                harmony.Patch(find, postfix: new HarmonyMethod(Self(nameof(FindPrefabPostfix))));
            }
            foreach (var after in Rules.Where(r => r.Section == "statics").Select(r => r.After).Distinct())
            {
                var target = AccessTools.Method(after) ?? throw new MissingMethodException("overrides: " + after);
                harmony.Patch(target, postfix: new HarmonyMethod(Self(nameof(StaticPostfix))));
            }
            // Set last: a half-installed file must leave the probe inactive, so the audit sees no log.
            _source = path;
            _text = text;
            Trace.Log("overrides: " + Rules.Count + " rule(s) from " + path);
        }

        private static void Parse(JObject root, string section, Action<Rule, JObject> fill)
        {
            if (!(root[section] is JArray array)) return;
            for (var i = 0; i < array.Count; i++)
            {
                var j = (JObject)array[i];
                var rule = new Rule { Section = section, Index = i, Set = j["set"] as JObject };
                if (rule.Set == null || !rule.Set.HasValues) throw new InvalidDataException($"overrides: {section}[{i}] has no set");
                fill(rule, j);
                Rules.Add(rule);
            }
        }

        private static string Required(JObject j, string key) =>
            (string)j[key] ?? throw new InvalidDataException("overrides: missing " + key);

        private static MethodInfo Self(string name) =>
            typeof(Overrides).GetMethod(name, BindingFlags.Static | BindingFlags.NonPublic);

        /// Before StagePrefix's field capture, so stages.jsonl records the values the stage ran with.
        internal static void ApplyStage(object instance, int order)
        {
            if (!Active || !(instance is ProceduralComponent)) return;
            var name = instance.GetType().Name;
            foreach (var rule in Rules.Where(r => r.Section == "stages" && r.Type == name))
            {
                if (rule.Where != null && !rule.Where.Properties().All(p => Matches(Read(instance, p.Name), p.Value))) continue;
                // A subclass override that calls base.Process enters StagePrefix twice for one instance.
                lock (Gate) { if (!Seen.Add("stage:" + rule.Index + ":" + RuntimeHelpers.GetHashCode(instance))) continue; }
                Apply(rule, instance, instance.GetType(), new Dictionary<string, object> { { "order", order } });
            }
            Flush();
        }

        private static void LoadPrefabsPostfix(string __0, GameObject[] __result)
        {
            if (__result == null || __0 == null) return;
            var folder = __0.TrimEnd('/').ToLowerInvariant() + "/";
            foreach (var go in __result)
                if (go != null) ApplyPrefab(folder + go.name.ToLowerInvariant() + ".prefab", go, "asset");
        }

        private static void FindPrefabPostfix(string strPrefab, GameObject __result)
        {
            if (__result != null && strPrefab != null) ApplyPrefab(strPrefab.ToLowerInvariant(), __result, "processed");
        }

        private static void ApplyPrefab(string path, GameObject go, string stage)
        {
            foreach (var rule in Rules)
            {
                if (rule.Section != "prefabs" || !path.Contains(rule.Path)) continue;
                try
                {
                    var type = rule.ComponentType ?? (rule.ComponentType = AccessTools.TypeByName(rule.Component))
                        ?? throw new TypeLoadException(rule.Component);
                    foreach (var target in Targets(path, go, type))
                    {
                        lock (Gate) { if (!Seen.Add(rule.Index + ":" + RuntimeHelpers.GetHashCode(target))) continue; }
                        Apply(rule, target, type, new Dictionary<string, object> { { "path", path }, { "copy", stage } });
                    }
                }
                catch (Exception ex) { Error(rule, ex); }
            }
        }

        /// Components live on the GameObject; PrefabAttributes (TerrainFilter, ...) live in the library.
        private static IEnumerable<object> Targets(string path, GameObject go, Type type)
        {
            if (!typeof(PrefabAttribute).IsAssignableFrom(type)) return go.GetComponents(type);
            var library = AccessTools.Field(typeof(PrefabAttribute), "server").GetValue(null);
            var findAll = AccessTools.Method(typeof(PrefabAttribute.Library), "FindAll", new[] { typeof(uint) }).MakeGenericMethod(type);
            return ((Array)findAll.Invoke(library, new object[] { StringPool.Get(path) })).Cast<object>();
        }

        private static void StaticPostfix(MethodBase __originalMethod)
        {
            var key = __originalMethod.DeclaringType?.Name + ":" + __originalMethod.Name;
            foreach (var rule in Rules.Where(r => r.Section == "statics" && r.After == key))
            {
                var type = AccessTools.TypeByName(rule.Type);
                if (type == null) { Error(rule, new TypeLoadException(rule.Type)); continue; }
                Apply(rule, null, type, new Dictionary<string, object>());
            }
        }

        private static void Apply(Rule rule, object target, Type type, Dictionary<string, object> where)
        {
            foreach (var p in rule.Set.Properties())
            {
                try
                {
                    var parts = p.Name.Split('.');
                    var owners = new List<(object owner, Type type, int index)>();
                    Owners(target, type, parts, 0, -1, owners);
                    foreach (var (owner, ownerType, index) in owners)
                    {
                        var old = Write(owner, ownerType, parts[parts.Length - 1], p.Value, out var now);
                        var record = new Dictionary<string, object>(where)
                        {
                            { "section", rule.Section }, { "rule", rule.Index }, { "type", type.Name },
                            { "member", p.Name }, { "old", Describe(old) }, { "new", Describe(now) },
                        };
                        if (index >= 0) record["index"] = index;
                        lock (Gate) { Applied.Add(record); rule.Hits++; _dirty = true; }
                    }
                }
                catch (Exception ex) { Error(rule, ex); }
            }
        }

        /// The objects holding the leaf of `parts`. Hops walk reference-typed members only (a struct hop
        /// would write to a copy); `name[]` fans out over every element of that list, `index` naming it.
        private static void Owners(object target, Type type, string[] parts, int at, int index, List<(object, Type, int)> owners)
        {
            if (at == parts.Length - 1) { owners.Add((target, type, index)); return; }
            var fan = parts[at].EndsWith("[]");
            var value = Get(Member(type, fan ? parts[at].Substring(0, parts[at].Length - 2) : parts[at]), target)
                ?? throw new NullReferenceException(string.Join(".", parts));
            if (!fan) { Hop(value, parts, at, index, owners); return; }
            var i = 0;
            foreach (var item in (System.Collections.IEnumerable)value) Hop(item, parts, at, i++, owners);
        }

        private static void Hop(object value, string[] parts, int at, int index, List<(object, Type, int)> owners)
        {
            var type = value?.GetType() ?? throw new NullReferenceException(string.Join(".", parts));
            if (type.IsValueType) throw new NotSupportedException(string.Join(".", parts) + ": struct intermediate");
            Owners(value, type, parts, at + 1, index, owners);
        }

        private static void Error(Rule rule, Exception ex)
        {
            Trace.Warn($"overrides: {rule.Section}[{rule.Index}] — {ex.Message}");
            lock (Gate)
            {
                Applied.Add(new Dictionary<string, object> { { "section", rule.Section }, { "rule", rule.Index }, { "error", ex.Message } });
                _dirty = true;
            }
        }

        private static object Write(object target, Type type, string member, JToken value, out object now)
        {
            var leaf = Member(type, member);
            var old = Get(leaf, target);
            // JSON numbers parse as double and narrow here; the port must read them the same way.
            now = value.ToObject(leaf is FieldInfo f ? f.FieldType : ((PropertyInfo)leaf).PropertyType);
            if (leaf is FieldInfo field) field.SetValue(target, now);
            else ((PropertyInfo)leaf).GetSetMethod(true).Invoke(target, new[] { now });
            return old;
        }

        private static object Read(object target, string path)
        {
            var type = target.GetType();
            foreach (var part in path.Split('.'))
            {
                if (target == null) return null;
                target = Get(Member(type, part), target);
                type = target?.GetType();
            }
            return target;
        }

        private static MemberInfo Member(Type type, string name) =>
            (MemberInfo)AccessTools.Field(type, name) ?? AccessTools.Property(type, name)
            ?? throw new MissingMemberException(type.Name, name);

        private static object Get(MemberInfo m, object target) =>
            m is FieldInfo f ? f.GetValue(target) : ((PropertyInfo)m).GetValue(target);

        private static bool Matches(object actual, JToken expected) =>
            expected.Type == JTokenType.String
                ? Describe(actual)?.ToString() == (string)expected
                : JToken.DeepEquals(JToken.FromObject(Describe(actual) ?? ""), expected);

        private static object Describe(object o) =>
            o == null || o is string || o.GetType().IsPrimitive ? o : o is Enum ? o.ToString() : (object)o.ToString();

        internal static object Summary() => !Active ? null : new Dictionary<string, object>
        {
            { "format", Format }, { "source", _source }, { "rules", Rules.Count },
        };

        internal static void Flush()
        {
            if (!Active) return;
            lock (Gate)
            {
                if (!_dirty && _flushed) return;
                _dirty = false;
                _flushed = true;
                Trace.WriteBytes("overrides.json", System.Text.Encoding.UTF8.GetBytes(_text));
                Trace.WriteJson("overrides-applied.json", new Dictionary<string, object>
                {
                    { "format", Format },
                    { "rules", Rules.Select(r => new Dictionary<string, object> { { "section", r.Section }, { "rule", r.Index }, { "hits", r.Hits } }).ToList() },
                    { "applied", new List<object>(Applied) },
                });
            }
        }
    }
}
