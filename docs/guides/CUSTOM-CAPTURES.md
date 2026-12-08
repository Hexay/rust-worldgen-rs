# Custom-settings captures

The oracle for custom-generator settings (`claude_docs/research/2026-10-26-rustmaps-parity/custom-generator-field-map.md`):
the probe runs the real server with a non-vanilla `WorldConfig` and/or field overrides, and records
exactly what it applied. Class-A WorldConfig rows need only the config file; class-A/B stage and
prefab rows need the overrides file.

## Commands

```
task probe:custom -- -Seed 12345 -Size 1000 -Full -Name 26139947-1000-12345-cfg-x -WorldConfig scripts/capture/custom/<cfg>.json
task probe:custom -- -Seed 12345 -Size 1000 -Full -Name 26139947-1000-12345-ovr-x -Overrides scripts/capture/custom/<ovr>.json
task decomp:gate                        # every setting in scripts/decomp/gate-settings.json: TRUSTED / BLOCKED
task decomp:gate -- WorldConfig Prefab  # per class: SAME / TRAMPOLINE / RENUMBERED / CHANGED / NOBASE / GONE
task decomp:gate -- -All                # control: every closure type that is not SAME
task tracediff -- ../traces/A ../traces/B
```

Both flags are orthogonal to the profile switches and to each other. Set `RUST_SERVER_DIR` to the
installed build. Name traces `<build>-<size>-<seed>-<suffix>`.

## WorldConfig (`-WorldConfig <file>`)

`probe-run.ps1` copies the file to `server/<identity>/mapx-worldconfig.json` and passes
`+world.configfile mapx-worldconfig.json` (resolved against `server.rootFolder`; a file because
`-ArgumentList` does not quote JSON). The file is the game's own format: Newtonsoft over a fresh
`WorldConfig`, so omitted keys keep class defaults.

**The game swallows a bad file** — `LoadFromJsonFile` only logs. The proof is the readback:
`world.json` `config` is `World.Config` as the stages saw it, `config.JsonString` is the text the
game parsed, and `configFile` is the convar. `custom-audit.ps1` fails the capture unless
`JsonString` equals the file. Weights in the readback are post-renormalisation; a port must copy that
arithmetic (`WorldConfig.LoadFromWorldConfig`), not the file's numbers.

## Overrides (`-Overrides <file>`, env `MAPX_OVERRIDES`)

`mapx-overrides/1`, designed so the port reads the identical file:

```json
{
  "format": "mapx-overrides/1",
  "stages":  [ { "type": "PlaceMonuments", "where": { "Description": "Fishing Villages" },
                 "set": { "MinDistanceSameType": 100 } } ],
  "prefabs": [ { "path": "monument/fishing_village/fishing_village_b.prefab",
                 "component": "PrefabParameters", "set": { "Count": 4 } } ],
  "statics": [ { "after": "TerrainMeta:Init", "type": "TerrainMeta", "set": { "BiomeAxisAngle": 90 } } ]
}
```

| section | matches | applied | port equivalent |
|---|---|---|---|
| `stages` | short type name of a `ProceduralComponent`; every `where` member equal (strings compare as text, enums by name) | in `StagePrefix`, **before** the field capture, so `stages.jsonl` already holds the overridden values | patch the replayed `stages.jsonl` fields at load |
| `prefabs` | lowercased prefab path `Contains` `path` (same rule as `WorldConfig.IsPrefabAllowed`) | postfix on `FileSystem.LoadPrefabs` (the asset copy `Prefab.FindPrefabNames` reads `Count` from) and on `GameManager.FindPrefab` (the processed copy `Prefab` holds); a `PrefabAttribute` type is set in `PrefabAttribute.server` | patch the `monuments.json` / rule records at load |
| `statics` | `after` = `Type:Method` | postfix on that method, static members only | override the derived value |

`set` keys are field or property names (private setters allowed); dotted paths walk reference-typed
members only, and `name[]` fans out over every element of a list (`Path.Rivers[].Width`, one
`overrides-applied.json` entry per element, with its `index`). The statics the port replays are
listed in `worldgen/src/runtime/overrides/statics.rs`. JSON numbers are parsed as f64 and narrowed to the member type — the port must do the
same, never parse straight to f32.

Every write lands in `overrides-applied.json` (`order` or `path`+`copy`, `old`, `new`) beside a
verbatim `overrides.json`; `custom-audit.ps1` fails the capture on any rule with zero hits or any
error. `world.json` carries `custom: true` and `overrides`, so a custom trace can never pass for a
vanilla one.

## Gating a capture on a different build

A capture is trusted for a setting only if `task decomp:gate` says every class it touches is SAME
between the installed build and the committed `snapshots/` (the port's build). The setting → class
map is `scripts/decomp/gate-settings.json`; add a row when a new setting gets an oracle. Run
`-All` as the control: it must list the classes that did change (proof the comparison can fail).

Not covered by the gate: native code (`RustNative.dll` — height/biome/topology run with the new
weights), Burst bodies, `ScriptableWorldConfig` assets, and prefab data in the bundles (`Count`,
`Priority`, `Tier`). The vanilla capture covers those for the default path: capture an explicit
default `WorldConfig` and `tracediff` it against the port's vanilla trace; any DIFF outside
per-run noise blocks every setting until explained.

## Gotchas

- `statics.json` differed between two same-build captures of one world taken with different profiles
  (`25675327-1000-12345` vs `-erosion`); cause unread, so don't score on it.
- `PrefabParameters.Count` duplicates names before the sort, so the stage's `Shuffle` draws change
  and every later prefab in that stage re-rolls — expected, and identical on the port.
- A stage rule whose `where` matches nothing is silent in-game; only the audit catches it.
- Build 26139947 defaults `server.autouploadmap(images)` ON; `probe-run.ps1` turns both off and
  fails a capture whose log says "uploaded to backend".
- Seed 12345 at size 1000 has no rivers even in vanilla, so it cannot exercise `Rivers: false`.
- The attribute and statics rules in `custom/overrides-fishing-villages.json` set vanilla values: they
  prove the hooks fire (`overrides-applied.json`), not that a changed value takes effect.
- A `TerrainFilter` rule on one prefab logged 26 distinct instances; whether the library hands the
  stage the instance that was written is unproven until a non-no-op attribute capture.
