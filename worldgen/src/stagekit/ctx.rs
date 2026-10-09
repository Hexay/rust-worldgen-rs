use std::path::Path;

use crate::terrain::context::Context;
use crate::formats::json::Value;
use crate::runtime::par::Par;
use crate::runtime::profile;
use crate::terrain::Terrain;

/// What a stage is given: the world as it stood at the boundary, plus its own scene configuration.
pub struct StageCtx<'a> {
    pub terrain: &'a Terrain,
    /// `seedIn` for this order. Stages take it by value and do not chain — see PORT-SPEC §3.
    pub seed: u32,
    /// `World.Seed` — the map's seed, not this order's. Distinct from `seed` above, which is
    /// `World.Seed + stage index`. The decor components hash the *world* seed together with the
    /// candidate position (`SeedEx.Seed`), so a stage that spelled this as `seed` would draw a
    /// plausible stream from the wrong offset.
    pub world_seed: u32,
    pub order: u32,
    /// The stage's class name from `stages.jsonl`. A stage that resolves a snapshot directory by
    /// name needs this rather than its own literal: `monument_terrain::run` serves `PlaceMonuments`
    /// and `PlaceMonumentsRoadside`, whose directories differ only here.
    pub class: &'a str,
    /// The maps as the stage found them, loaded from the `-in` boundary.
    pub input: &'a Context,
    /// The stage's scene-serialised instance fields, from this order's `stages.jsonl` record.
    /// Placement stages carry all their constants here; terrain-field stages carry none.
    pub fields: &'a Value,
    /// The resolved `-in` snapshot directory. The layout stages read their inputs from here with
    /// `path::dump::read(dir, kind)` and `landmarks::read(dir.join("landmarks.json"))` rather than
    /// having every stage pay to parse paths it does not use.
    pub input_dir: &'a Path,
    /// The trace root, for the rare stage whose real input is not its own boundary.
    /// `GenerateErosion` hands `GenerateErosionSplat` a float height delta 120 orders later through
    /// a static, and the snapshots quantise height to i16 — one step is 0.03 m, three decades above
    /// the deltas that matter — so it cannot be differenced back out. The only route to it is
    /// re-running erosion from *its* `-in` snapshot, which needs the trace, not this boundary.
    pub trace: &'a Path,
    /// Chunked fan-out, for stages with a per-cell sweep. Every `par` split writes only its own
    /// index, so the thread count cannot change output — which is why this is not gated behind
    /// `--threads` the way `erosion` is, and why a stage may use it without weakening its fixture.
    pub par: Par,
    /// Per-phase timing inside the stage, printed by `stage --profile`. A no-op unless enabled, so
    /// a stage can leave the calls in permanently.
    pub profile: &'a profile::Shared,
    /// Whether the caller will read [`StageOut::added`](super::StageOut::added).
    ///
    /// **A cost switch, not a correctness one** — every stage's layer claims are identical either
    /// way. `PlaceMonuments`' `added` is the only expensive claim in the tree: producing it means
    /// running the instance's whole `8 × 10 000` search, which at size 4500 is millions of
    /// candidates per instance. Only `chain` consumes it, and `verify.ps1` drives `stage` once per
    /// order — so leaving this on by default would spend hours per sweep computing something
    /// nothing reads. `stage --claims` turns it back on for diagnosing one order.
    pub claims: bool,
    /// Path to `RustNative.dll`. Not every stage is pure managed code: `PathList.GetRadius` bottoms
    /// out in `Noise.SimplexUnsigned`, so the river stages delegate to the game's own library for
    /// the same reason the base layers do — the algorithm is x86-64, not IL.
    pub dll: &'a str,
    /// Bakes and rules pins — see [`crate::runtime::inputs`]. A stage opens a bake only when it runs.
    pub inputs: &'a crate::runtime::inputs::Inputs,
    pub switches: &'a crate::runtime::inputs::Switches,
    pub debug: &'a crate::runtime::inputs::Debug,
    /// The paths every earlier stage produced, for a driver with no capture to read them from.
    ///
    /// Empty for `stage`, `chain` and `verify.ps1`, which all take their paths from the boundary —
    /// the same absence-keyed rule the other trace-free fallbacks use, so no scored row changes.
    /// `generate` passes its accumulator, which is the only way the object placers see a path at all
    /// when there is no `paths.json` anywhere.
    pub paths: &'a [(&'static str, Vec<crate::stagekit::path::PathList>)],
    /// Every `World.AddPrefab` an earlier stage made, in call order — the accumulator behind
    /// `TerrainMeta.Path.Monuments` when there is no `landmarks.json` to read it from.
    ///
    /// Empty for `chain` and `stage` except at `ProcessProceduralObjects`: `chain` passes its walk's
    /// own, `stage` rebuilds them from `prefabs.json` — see `lab/stage/accumulate.rs`.
    pub spawns: &'a [crate::formats::addprefab::Added],
    /// The `procgenNodes` chains earlier stages in this run produced, keyed by path name.
    ///
    /// Empty for `stage`, `chain` and `verify.ps1`, which read them from the boundary's
    /// `paths.json` — see [`Self::procgen_of`].
    pub procgen: &'a [(String, Vec<[i32; 2]>)],
    /// Every runtime `AddToHeightMap` the walk has built so far — see [`StageOut::procedural`](super::StageOut::procedural).
    /// Passed only to `ProcessProceduralObjects` outside `generate`, as [`Self::spawns`] is.
    pub procedural: &'a [crate::unity::physx::Placed],
    /// Products earlier stages in this walk handed on outside any layer — see [`super::Handoff`].
    pub handoff: &'a super::Handoff,
}

impl StageCtx<'_> {
    /// `assetrules::locate` for this stage's trace, honouring the rules pin.
    pub(crate) fn asset_rules(&self) -> Result<std::sync::Arc<crate::prefab::assetrules::AssetRules>, String> {
        crate::prefab::assetrules::locate(self.trace, self.inputs.rules.asset_rules.as_deref())
    }

    /// The `procgenNodes` chain for one path — the boundary's, or the one this run built.
    ///
    /// `None` means genuinely no chain, which a caller must not read as an empty one: seeding a
    /// route from an empty anchor list redirects it and still produces a plausible network, which is
    /// why `prior_roads` refuses on `Procgen::Unrecorded` rather than defaulting.
    pub(crate) fn procgen_of(&self, name: &str) -> Option<Vec<[i32; 2]>> {
        self.procgen.iter().find(|(path, _)| path == name).map(|(_, nodes)| nodes.clone())
    }

    /// Every path of `kind` as this stage finds it — the boundary's, or the ones earlier stages in
    /// this run produced when there is no boundary.
    ///
    /// **Every path-claiming stage must use this rather than reading the boundary directly.** A
    /// stage claims every path of its kind, so the last claim is that kind's final state: one that
    /// reads an absent `paths.json`, gets nothing and claims nothing *erases* what an earlier stage
    /// built.
    pub(crate) fn paths_of(&self, kind: &str) -> Result<Vec<crate::stagekit::path::PathList>, String> {
        let mut boundary = crate::stagekit::path::dump::read_lists(self.input_dir, kind)?;
        if !boundary.is_empty() {
            // Snapshots never record `Hierarchy`; see `path::dump::hierarchy_by_name`.
            if let Ok(hierarchy) = crate::stagekit::path::dump::hierarchy_by_name(self.trace) {
                for list in &mut boundary {
                    if let Some(&value) = hierarchy.get(&list.name) {
                        list.hierarchy = value;
                    }
                }
            }
            return Ok(boundary);
        }
        Ok(self
            .paths
            .iter()
            .filter(|(name, _)| *name == kind)
            .flat_map(|(_, lists)| lists.clone())
            .collect())
    }
}
