# Lockstep: retargeting the port to a new game build

Ordered checklist. Current pin and corpus state: [TARGET-BUILD](../status/TARGET-BUILD.md). The
machine-readable pin is `port-build.env`; a retarget edits that file and nothing else in code.
Background every step marked ⏱. Derivation and timings: `claude_docs/research/2026-12-08-audit/07-staging-update.md`.

Target `public` (or `release`), not `staging`: staging moves weekly, and a capture set spanning two
builds is a vintage cross that reads as rounding bugs. Staging is an early-warning check only.

## 0. Preconditions

- ≥ 20 GB free on the capture disk (install ≈ 6 GB, a 4500 `-AllStages` capture ≈ 13.5 GB). If not,
  run captures on the capture box (`/opt/mapx`) instead.
- Work in a worktree off current `main`; the probe must be built from it (`git merge-base --is-ancestor b5e6657 HEAD`).

## 1. Install side by side (≈ 20 min)

```
C:/steamcmd/steamcmd.exe +force_install_dir C:/rust-builds/<branch>-<buildid> +login anonymous +app_update 258550 -beta <branch|none> validate +quit
```

Never update an existing install in place (rotated betas fail with Access Denied; mid-sweep updates
fake `error 126`). Check `steamapps/appmanifest_258550.acf`: `buildid` is the one you pinned,
`StateFlags 4`, `BetaKey` is the intended branch. The exit code means nothing. If Steam delivered a
different buildid, stop and re-pin.

## 2. Is anything native different? (1 min)

Hash `RustNative.dll` and `lib_burst_generated.dll` against the previous install. Identical means
the base layers cannot have moved. Different means expect [NATIVE-READING](../spec/NATIVE-READING.md) work.

## 3. Decompile and diff (30 s run + 30–90 min reading)

`RUST_SERVER_DIR=<new> task decomp:snapshot -- -Label build-<id>`, then `task decomp:diff`, then
`task decomp:gate`. Read closure body diffs and `-- members --`; skip renumbered Burst trampolines.
New `*Ex` classes or `ProceduralObject` subclasses need `extraRoots`. Commit `snapshots/` alone.
Details: [DECOMP-DIFF](DECOMP-DIFF.md).

## 4. Cheapest oracle: the vintage cross (≈ 1–1.5 h ⏱)

Capture only the mapcheck refs on the new build (`-MapOnly`), then run `task mapcheck` with the
*old* `PORT_BUILD` still pinned. Every row BIT-EXACT ⇒ worldgen is unchanged: skip 5–7, go to 8.

## 5. Bake (15–30 min ⏱)

`task bake` (needs `PHYSX_SRC`) into `bakes/<id>`, then `task artefacts -- --build <id>`.

## 6. Capture the corpus (4–6 h ⏱, mostly unattended)

Every boot passes `+server.autouploadmap false +server.autouploadmapimages false` (`probe-run.ps1`
does; ad-hoc boots must too). Read the protocol from the first `world.json` `mapFileName`.

| trace | command |
|---|---|
| `<id>-1000-12345` | `task probe:run -- -Seed 12345 -Size 1000 -Full -PlacementMatrix '*' -Name <id>-1000-12345 -Verify` |
| `<id>-4500-1337` | same with `-Seed 1337 -Size 4500 -AllStages` |
| `<id>-6000-1337-rules` | `task probe:rules -- -Name <id>-6000-1337-rules` |
| `<id>-<size>-<seed>-assetrules` | `-AssetRules`, at 1000, 4500 and 6000 |
| `-procobj`, `-erosion`, `-gjk-witness`, `-2000-777-dungeon` (`-DungeonGrid`) | see [PROBE-RUNBOOK](PROBE-RUNBOOK.md) |

Stage orders are runtime counters: re-read them from the new `stages.jsonl`; never reuse old ones.
Set `MAPX_RULES_TRACE` explicitly.

- **Rules record only what the world spawns.** Child monuments (the tunnel entrances inside dungeon
  intersections) reach `Path.Monuments` only where spawned, so the rules world must spawn every
  variant: 6000/1337 has both `train_tunnel_double_entrance` and `_b_72m`. A 1000 or single-variant
  4500 rules capture fails `rules::read` at 4500+.
- **Asset rules are per size.** `MinWorldSize` prefabs (`mountain_1`, ≥ 5000) load only at that size;
  `assets_for` in `scripts/verify/inputs.sh` picks the row's size.
- A `-PlacementMatrix '*'` dump caps at 4500; a scoped uncapped sibling (`-matrix`) serves `chain`,
  and monuments outside it derive from the spawn records.

## 7. Port (3–5 h at the 289 rate; unbounded if native moved)

First divergence first: `worldgen generate --snapshots`, then `task chain`, then `task verify` on
that stage's row. One stage at a time. `chain` applies monument terrain at the captured transforms,
so a new placement gate (27148878's `HeightBlendOverlapsTopology`) shows only under `generate` and
`mapcheck`.

## 8. Retarget and re-baseline (30 min + gate ⏱)

1. Edit `port-build.env` (`PORT_BUILD`, `PORT_PROTOCOL`, `RUST_SERVER_DIR`), then `touch worldgen/build.rs`.
   Bump `PORT_PROTOCOL` even if it looks unchanged — an unbumped protocol hid real diffs as STALE for 26 days at 288.
2. Re-check by hand: `chain:control` `ORDER` (GenerateSplat's order in the new 1000 `stages.jsonl`;
   the run must go red), `LIGHTHOUSE` in `envvolume/bake/tests.rs`, test values copied from the
   previous build's captures, and the rules pins in `scripts/verify/inputs.sh`.
3. `task test`, `task chain`, `task verify:all`, `task mapcheck`; then `task golden:record` and `task gate`.
   Read the printed tally, not the exit code.
4. Update [TARGET-BUILD](../status/TARGET-BUILD.md). Retire the previous build's traces and any
   build switches in code.
