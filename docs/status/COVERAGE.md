# What is proven bit-exact

The method for claiming a stage bit-exact, and how to re-measure it. Current target and corpus
state: [TARGET-BUILD](TARGET-BUILD.md). The last per-stage tallies (build 287) are in
[history/COVERAGE-287.md](../history/COVERAGE-287.md); derivations and older tallies in
[COVERAGE-evidence.md](../../claude_docs/research/2026-10-03-doc-trims/COVERAGE-evidence.md).

## The four claims, kept apart

"Tested bit-exact" is four claims and conflating them is the whole risk:

- **A — registered.** An entry in `worldgen/src/stages/registry.rs::all()`, keyed by class (+
  `Description` where instances differ). Unregistered stages print `not ported` and `verify.ps1`
  drops the row: silently absent, not failing.
- **B — scored.** A row in `verify.ps1`'s output against a captured boundary. **SKIP is not a pass**
  — the exit code excludes skips on purpose, because "inputs absent" differs from "wrong".
- **C — exact.** PASS, at which size, against which trace, on which build.
- **D — meaningful.** Where the `-in` and `-out` snapshots are byte-identical on every claimed layer,
  "wrote nothing" and "correct" are the same row. **A stage passing only in that regime is not
  proven.**

D is measured by diffing each boundary's snapshot pair per layer (`scripts/capture/layers.py`,
resolving `same-as.txt`) and intersecting the moved set with what the port claimed.

## Re-measuring

Needs a corpus captured on the target build ([TARGET-BUILD](TARGET-BUILD.md)); the rows are in
`scripts/verify/verify-all.sh`.

```
py -3 scripts/capture/coverage.py <trace>          # registered x moved partition (claim D)
py -3 scripts/capture/layers.py <trace>            # which boundary moves which layer
task verify:all                                    # per-stage sweep; rows in scripts/verify/verify-all.sh
task verify -- -Trace <abs trace> -Seed S -Size N  # one trace
task chain -- --trace <trace> --size N             # replay on the port's own state; catches carried errors
```

- **Quote every tally with its build.** Read the printed tally, not the exit code.
- **Not from a worktree.** `verify.ps1` resolves `traces/` relative to the cargo root and does not
  read `MAPX_TRACES`; run rows by hand with absolute `-Trace` paths, or from the main tree.
- **Placement bake required.** Every `TerrainPlacement` consumer (eleven `PlaceMonuments` orders,
  `PlaceRoadObjects`, `PlacePowerlineObjects`, `GenerateDungeonGrid`) exits on `no bake`. The bake is
  keyed on `monuments.bundle`, so a game update invalidates it; recipe in
  docs/guides/PLACEMENT-BAKE.md §"Running it". One matching texture hash is not bake equivalence.
- **Pin rules by build.** A world capture runs `MAPX_MONUMENT_RULES=0`; without `MAPX_RULES_TRACE`
  the rules come from whichever sibling sorts first — possibly another build. `task probe:rules`
  captures them; a `degraded::note` names the source either way.

## Harness markers

`cli/stage.rs` emits these and `verify.ps1` maps each to a SKIP row (a shared `Untested-Reason` used by
both the stage table and the per-boundary loop), so a claim that scored nothing cannot read as a pass:

- **`UNSCORED`** — the capture holds no truth for any claim.
- **`VACUOUS`** — every scored claim is byte-identical between `-in` and `-out`.
- **`PARTIAL`** — some claims scored, some had no truth. Stays a PASS, says what it missed.
- **`UNTESTABLE`** — the *trace* lacks an input the stage needs. **Not** for a gate the port has not
  transcribed — that must still fail. `placer::require_scene` is its only caller;
  `stagekit::UNTESTABLE` documents the rule.

`verify.ps1` treats an empty fixture as missing and skips zero-byte `monument-draws-*.bin`.
