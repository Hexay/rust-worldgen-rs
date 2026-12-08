//! Everything a run reads besides `(seed, size)`: baked libraries, rules pins, behaviour switches
//! and debug probes. The library never reads the environment; the binaries build these
//! (`cli/env.rs`) and stages read them through `StageCtx::{inputs, switches, debug}`.
//! The variable each field comes from is in docs/guides/ENVIRONMENT.md.
//!
//! Every path is held, not loaded: a stage opens its bake only when it runs, as it always has.

use std::path::{Path, PathBuf};

/// The `tools/prefabbake` / `tools/placementbake` artefacts, by path. `None` is "not supplied";
/// the stage that needs one refuses with its own message.
#[derive(Default, Clone)]
pub struct Bakes {
    pub height_maps: Option<PathBuf>,
    pub path_meshes: Option<PathBuf>,
    pub dungeon_parts: Option<PathBuf>,
    pub path_connects: Option<PathBuf>,
    pub dungeon_base: Option<PathBuf>,
    pub env_volumes: Option<PathBuf>,
    pub footprints: Option<PathBuf>,
    pub placements: Option<PathBuf>,
    pub monuments_bundle: Option<PathBuf>,
}

/// Where the rule dumps come from when the trace does not hold them.
#[derive(Default, Clone)]
pub struct Rules {
    /// `generate --rules`: decides where the work directory goes — see `pipeline::genesis::work_dir`.
    pub trace: Option<PathBuf>,
    /// A rules trace (or a file in one) tried before the trace's own and its siblings. Name it
    /// rather than relying on sibling sort order — see `monument::rules::candidates`.
    pub pin: Option<PathBuf>,
    /// An `assetrules.json`, or a directory holding one, tried first by `assetrules::locate`.
    pub asset_rules: Option<PathBuf>,
    /// A `monuments.json` for the rail stages' monument connects, overriding the trace's own.
    pub monuments: Option<PathBuf>,
}

#[derive(Default, Clone)]
pub struct Inputs {
    /// A trace whose `stages.jsonl` is the stage sequence — `generate` only. See
    /// `pipeline::Prepared::schedule`.
    pub schedule: Option<PathBuf>,
    /// `RustNative.dll`, for the stages that delegate to the game's own library.
    pub dll: String,
    pub bakes: Bakes,
    pub rules: Rules,
    /// `World.Config` for this run: `generate`'s `--custom`/`--world-config`, or the capture's
    /// recorded `config` under `chain` and `stage`. Vanilla by default.
    pub config: crate::runtime::config::WorldConfig,
    /// `generate --overrides`, or the stage-field rules `--custom` translates to. Empty by default.
    pub overrides: crate::runtime::overrides::Overrides,
}

impl Inputs {
    pub(crate) fn rules_pin(&self) -> Option<&Path> {
        self.rules.pin.as_deref()
    }
}

/// Switches that change what a stage computes.
#[derive(Default, Clone)]
pub struct Switches {
    /// Swap the transcribed native 4x4 inverse for the f64 reference — see `terrainplacement::apply`.
    pub wtl_exact: bool,
}

/// Probes, dumps and watches. None of them changes a layer.
#[derive(Default, Clone)]
pub struct Debug {
    /// `x,z;x,z` points for `PlaceMonumentsRoadside`'s nearest-candidate report; any value also
    /// turns on `roadside::place`'s gate funnel.
    pub roadside_probe: Option<String>,
    /// File to stream every roadside candidate's gate outcome into.
    pub roadside_stream: Option<PathBuf>,
    /// `spawndump::diff` prints every differing spawn, not only the first per kind.
    pub spawn_blame: bool,
    pub decor_roadside_probe: bool,
    /// File for `GenerateDungeonBase`'s per-segment `FromToRotation` operands.
    pub dungeon_fromto: Option<PathBuf>,
    /// Directory `monument_terrain` writes its claimed layers and height traces into.
    pub stage_dump: Option<PathBuf>,
    /// The order whose monument placement inputs `monument_terrain::select` prints.
    pub placed_dump: Option<String>,
    pub power_endpoints: bool,
    /// Directory for `ProcessProceduralObjects`' layer and object dumps.
    pub procobj_dump: Option<PathBuf>,
    /// The probe's alpha dump, to cross-check the derived `AddToAlphaMap` objects against.
    pub procobj_alpha: Option<PathBuf>,
    /// `row,col;row,col` cells the procedural-object height half reports on.
    pub height_watch: Option<String>,
    /// The same for the water half.
    pub water_watch: Option<String>,
    pub rail_probe: bool,
    /// Record every height write per cell — `terrainplacement::maps::Maps::height_trace` and
    /// `terrainmodifier::trace`.
    pub height_trace: bool,
    /// Bypass `json::deflated_file`'s on-disk cache.
    pub no_deflate_cache: bool,
}
