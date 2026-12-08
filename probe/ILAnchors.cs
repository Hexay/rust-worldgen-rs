using System;
using System.Collections.Generic;
using System.Reflection;
using System.Reflection.Emit;
using HarmonyLib;

namespace MapExplorer.WorldProbe
{
    /// <summary>
    /// Semantic IL anchors shared by the transpilers: locals are named by what they are stored into
    /// or passed to, never by slot number, so a recompiled stage still binds.
    /// </summary>
    internal static class ILAnchors
    {
        internal static bool IsLoad(CodeInstruction instruction)
        {
            var name = instruction.opcode.Name ?? "";
            return name.StartsWith("ldloc", StringComparison.Ordinal) &&
                   !name.StartsWith("ldloca", StringComparison.Ordinal);
        }

        internal static bool IsAddressLoad(CodeInstruction instruction) =>
            (instruction.opcode.Name ?? "").StartsWith("ldloca", StringComparison.Ordinal);

        internal static bool IsStore(CodeInstruction instruction) =>
            (instruction.opcode.Name ?? "").StartsWith("stloc", StringComparison.Ordinal);

        /// <summary>`ldarg`/`ldarg.N`/`ldarg.s`, but never `ldarga` — that pushes an address.</summary>
        internal static bool IsArgLoad(CodeInstruction instruction)
        {
            var name = instruction.opcode.Name ?? "";
            return name.StartsWith("ldarg", StringComparison.Ordinal) &&
                   !name.StartsWith("ldarga", StringComparison.Ordinal);
        }

        internal static int LocalIndex(CodeInstruction instruction)
        {
            var name = instruction.opcode.Name ?? "";
            if (name.StartsWith("ldloc.", StringComparison.Ordinal) ||
                name.StartsWith("stloc.", StringComparison.Ordinal))
            {
                if (int.TryParse(name.Substring(6), out var inline)) return inline;
            }
            if (instruction.operand is LocalBuilder builder) return builder.LocalIndex;
            if (instruction.operand is int index) return index;
            if (instruction.operand is byte small) return small;
            return -1;
        }

        internal static CodeInstruction Clone(CodeInstruction instruction) =>
            new CodeInstruction(instruction.opcode, instruction.operand);

        /// <summary>The ldloc reading the slot a stloc/ldloca names, in the matching short/long form.</summary>
        internal static CodeInstruction LoadOf(CodeInstruction instruction)
        {
            var op = instruction.opcode;
            if (op == OpCodes.Stloc_0) return new CodeInstruction(OpCodes.Ldloc_0);
            if (op == OpCodes.Stloc_1) return new CodeInstruction(OpCodes.Ldloc_1);
            if (op == OpCodes.Stloc_2) return new CodeInstruction(OpCodes.Ldloc_2);
            if (op == OpCodes.Stloc_3) return new CodeInstruction(OpCodes.Ldloc_3);
            if (op == OpCodes.Stloc_S || op == OpCodes.Ldloca_S) return new CodeInstruction(OpCodes.Ldloc_S, instruction.operand);
            if (op == OpCodes.Stloc || op == OpCodes.Ldloca) return new CodeInstruction(OpCodes.Ldloc, instruction.operand);
            return IsLoad(instruction) ? Clone(instruction) : null;
        }

        internal static int IndexOfCall(List<CodeInstruction> code, MethodInfo method, int from = 0)
        {
            if (method == null) return -1;
            for (var i = Math.Max(0, from); i < code.Count; i++)
                if (code[i].operand is MethodInfo called &&
                    called.Name == method.Name && called.DeclaringType == method.DeclaringType) return i;
            return -1;
        }

        /// <summary>
        /// A clone of the load feeding a stfld of `ownerType.field`. Arguments count as well as locals
        /// when <paramref name="args"/> is set; the result is only ever cloned onto the stack.
        /// </summary>
        internal static CodeInstruction LoadStoredInto(List<CodeInstruction> code, string ownerType, string field, bool args)
        {
            for (var i = 1; i < code.Count; i++)
            {
                if (code[i].opcode != OpCodes.Stfld) continue;
                if (!(code[i].operand is FieldInfo target) || target.Name != field) continue;
                if (target.DeclaringType == null || target.DeclaringType.Name != ownerType) continue;
                if (IsLoad(code[i - 1]) && LocalIndex(code[i - 1]) >= 0) return Clone(code[i - 1]);
                if (args && IsArgLoad(code[i - 1])) return Clone(code[i - 1]);
            }
            return null;
        }

        /// <summary>Index of the Schedule/ScheduleByRef call generic over the named job type.</summary>
        internal static int ScheduleOf(List<CodeInstruction> code, string jobType, int from = 0)
        {
            for (var i = Math.Max(0, from); i < code.Count; i++)
            {
                if (!(code[i].operand is MethodInfo method) || !method.IsGenericMethod) continue;
                if (!method.Name.StartsWith("Schedule", StringComparison.Ordinal)) continue;
                foreach (var argument in method.GetGenericArguments())
                    if (argument.Name == jobType) return i;
            }
            return -1;
        }
    }
}
