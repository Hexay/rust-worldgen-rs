using System;
using System.Collections;
using System.Collections.Generic;
using System.Reflection;
using UnityEngine;

namespace MapExplorer.Rerun
{
    /// <summary>
    /// Blocker 9: the pipeline stages are objects, and some accumulate.
    ///
    /// ProceduralComponents are scene components that outlive a run, so a private field like
    /// GenerateDungeonBase.segmentsTotal carries the previous run's contents into the next one.
    /// Resetting global world state is not enough — the stages themselves have to be reset.
    ///
    /// Only lists that were EMPTY before the first run are cleared. That distinguishes runtime
    /// accumulators from scene-configured data: a stage's rotation table or prefab list is populated
    /// at baseline and must survive, while an accumulator starts empty and must not.
    /// </summary>
    internal static class StageState
    {
        private struct Slot
        {
            internal Component Owner;
            internal FieldInfo Field;
        }

        private static readonly List<Slot> Accumulators = new List<Slot>();

        internal static void Capture(object worldSetup)
        {
            Accumulators.Clear();

            var root = worldSetup as Component;
            if (root == null)
            {
                Log.Warn("WorldSetup is not a Component — stage state cannot be reset (blocker 9)");
                return;
            }

            var stages = root.GetComponentsInChildren<ProceduralComponent>(includeInactive: true);
            foreach (var stage in stages)
            {
                for (var type = stage.GetType(); type != null && type != typeof(MonoBehaviour); type = type.BaseType)
                {
                    foreach (var field in type.GetFields(BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly))
                    {
                        object value;
                        try { value = field.GetValue(stage); } catch { continue; }

                        // Arrays are fixed-size scene data and their IList.Clear throws anyway.
                        if (!(value is IList list) || value is Array) continue;
                        if (list.Count != 0) continue;

                        Accumulators.Add(new Slot { Owner = stage, Field = field });
                    }
                }
            }

            Log.Info($"stage state: watching {Accumulators.Count} empty list field(s) across {stages.Length} stages");
        }

        internal static void Reset()
        {
            var cleared = new List<string>();
            foreach (var slot in Accumulators)
            {
                try
                {
                    if (slot.Owner == null) continue;
                    if (!(slot.Field.GetValue(slot.Owner) is IList list) || list.Count == 0) continue;

                    cleared.Add($"{slot.Owner.GetType().Name}.{slot.Field.Name}={list.Count}");
                    list.Clear();
                }
                catch (Exception ex)
                {
                    Log.Warn($"could not clear {slot.Owner?.GetType().Name}.{slot.Field.Name} — {ex.Message}");
                }
            }

            Log.Info("stage state cleared: " + (cleared.Count > 0 ? string.Join(" ", cleared) : "<nothing accumulated>"));
        }
    }
}
