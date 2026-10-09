# Dungeons — superseded, read `stages/dungeon_base.rs` and `stages/dungeon_grid.rs` instead

**Both stages are ported.** This file was a plan written 2026-09-02 morning against
`traces/rules-12345-1000-dungeon`; by that evening a concurrent session had built both ports. Do not
work from the plan below — work from the module docs, which are written from measurement.

| | where | state as of 2026-09-02 20:50 |
|---|---|---|
| `GenerateDungeonBase` @104 | `worldgen/src/stages/dungeon_base/` | 52/54 segments bit-exact; the 2 misses differ only in the sign of a zero |
| `GenerateDungeonGrid` @49 | `worldgen/src/stages/dungeon_grid/` | scored against the 20 `"Dungeon"` records in `prefabs.json`; size 4500 unmeasured, phase 7 (rail replacement) unported and refused rather than skipped |

**Both were uncommitted in the main tree when this was written** — `dungeon_base/` modified,
`dungeon_grid/` untracked. If they are not in your worktree, that is why; see
`concurrent-sessions-on-this-repo` in the memory store before assuming they are gone or unfinished.

## Three corrections to the superseded plan

Kept because each was wrong in a way that would cost time to rediscover, not because the plan is
worth reviving.

1. **`OrderByDescending` appears twice in `GenerateDungeonBase`, not three times** — the entrance
   pass and the second-end pass. The third is in `GenerateDungeonGrid` (`array5` by `Priority`).
   Verified by count against the decompiled bodies from build 287. The stability argument still
   holds and is the reason to keep counting them.

2. **The oracle key in `dungeon.json` is `segments`, not `segmentsTotal`.** `segmentsTotal` is the
   C# field name; the dump writes it as `segments`.

3. **The grid stage has no segment-level oracle and never did.** `dungeon.json`'s
   `GenerateDungeonGrid` entry carries entrances and folders only — the plan's "score both against
   `dungeon.json`" was true for the base stage alone. The grid port is scored against
   `prefabs.json`'s `"Dungeon"` category records instead, which is a *stronger* oracle than the
   plan proposed: it pins prefab id, position, euler rotation and scale per spawn.

## One thing neither port owns

`dungeonrules.json` is ~662 MB in all ten captures that carry it, of which ~634 MB is a `$depth`
stub per prefab-library entry, 5,875,260 of them. Fixed at source on `lane-probe` (039d01b) by
dropping the `prefabAttribute` and `gameManager` back-references in `PrefabRules.Attributes`, the
way `AssetRuleSweep` already did. **Existing captures still carry it** and the fix is built but not
deployed — deploying overwrites the shared HarmonyMods DLL for every session on the box. No
`$budget` marker appears in any of those files, so nothing was truncated: this is size, not loss.
