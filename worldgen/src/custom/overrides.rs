//! The RustMaps members that set a stage-instance field, a prefab component field or a static —
//! written in the probe's `mapx-overrides/1` model ([`crate::runtime::overrides`]), so the document
//! this builds is also the oracle's `-Overrides` file. Which game field each member maps to, and
//! the semantics chosen where RustMaps' own are unknown: docs/guides/CUSTOM-GENERATOR.md.

use std::collections::BTreeMap;

use crate::formats::json::Value;
use crate::runtime::overrides::{Overrides, PrefabRule, StageRule, StaticRule};

const INIT: &str = "TerrainMeta:Init";

/// Main Monuments' `ResourceFolder`: one instance loads the four size folders.
const MAIN: &str = "monument/xlarge,monument/large,monument/medium,monument/small";

/// `(stage type, ResourceFolder)` of the stage that loads `folder`, or `None` for one this module
/// cannot address: decor and powerline folders, and the offshore stage (no same-type distance).
pub(super) fn stage_of(folder: &str) -> Option<(&'static str, &str)> {
    match folder {
        "monument/xlarge" | "monument/large" | "monument/medium" | "monument/small" => Some(("PlaceMonuments", MAIN)),
        "monument/roadside" => Some(("PlaceMonumentsRoadside", folder)),
        "monument/offshore" => None,
        f if f.starts_with("decor/") || f.starts_with("power substations/") => None,
        f => Some(("PlaceMonuments", f)),
    }
}

/// The folder of a `prefabs::blocking` entry: `monument/large/x.prefab` → `monument/large`.
pub(super) fn folder_of(path: &str) -> &str {
    path.trim_end_matches('/').rsplit_once('/').map_or(path, |(dir, file)| if file.ends_with(".prefab") { dir } else { path.trim_end_matches('/') })
}

/// Whether a prefab rule on `path` reaches a record the port reads: the monument stages' folders.
pub(super) fn prefab_addressable(path: &str) -> bool {
    let folder = folder_of(path);
    folder == "monument/offshore" || stage_of(folder).is_some()
}

/// `BiomeAngle` / `LootAngle` enum → degrees. The game has no such enum; these put the named
/// biome or tier at the named edge (see docs/guides/CUSTOM-GENERATOR.md for how they were read).
pub(super) const BIOME_DEGREES: [(&str, f64); 4] =
    [("TopSnowBottomDesert", 0.0), ("LeftDesertRightSnow", 90.0), ("TopDesertBottomSnow", 180.0), ("LeftSnowRightDesert", 270.0)];
pub(super) const LOOT_DEGREES: [(&str, f64); 4] =
    [("TopTier2BottomTier0", 0.0), ("LeftTier0RightTier2", 90.0), ("TopTier0BottomTier2", 180.0), ("LeftTier2RightTier0", 270.0)];

#[derive(Default)]
pub(super) struct Writes {
    stages: Vec<(String, String, BTreeMap<String, Value>)>,
    prefabs: Vec<PrefabRule>,
    /// One rule per `(after, type)`, in first-write order.
    statics: Vec<StaticRule>,
}

impl Writes {
    /// `MinWorldSize = 0` on every instance of `kind` (a ring stage has one).
    pub(super) fn force(&mut self, kind: &str, folder: Option<&str>) -> Result<(), ()> {
        self.stage(kind, folder.unwrap_or(""), "MinWorldSize", Value::Number(0.0), Merge::Equal)
    }

    /// One field of the stage `(kind, ResourceFolder)`; `""` matches every instance of `kind`.
    /// `Err` when another member already set it to a different value under [`Merge::Equal`].
    pub(super) fn stage(&mut self, kind: &str, folder: &str, member: &str, value: Value, merge: Merge) -> Result<(), ()> {
        let at = match self.stages.iter().position(|(k, f, _)| k == kind && f == folder) {
            Some(at) => at,
            None => {
                self.stages.push((kind.to_string(), folder.to_string(), BTreeMap::new()));
                self.stages.len() - 1
            }
        };
        let set = &mut self.stages[at].2;
        match (set.get(member), merge) {
            (Some(old), Merge::Equal) if *old != value => return Err(()),
            (Some(Value::Number(old)), Merge::Min) if value.number().is_some_and(|new| new >= *old) => return Ok(()),
            _ => {}
        }
        set.insert(member.to_string(), value);
        Ok(())
    }

    pub(super) fn prefab(&mut self, path: &str, component: &str, member: &str, value: Value) {
        self.prefabs.push(PrefabRule { path: path.to_string(), component: component.to_string(), set: vec![(member.to_string(), value)] });
    }

    pub(super) fn axis(&mut self, biome: Option<&str>, loot: Option<&str>) {
        let degrees = |table: &[(&str, f64)], name: Option<&str>| table.iter().find(|(n, _)| Some(*n) == name).map(|(_, d)| *d);
        let biome = degrees(&BIOME_DEGREES, biome);
        // RustMaps: a Default loot angle follows a set biome angle plus 90 degrees.
        let loot = degrees(&LOOT_DEGREES, loot).or(biome.map(|b| (b + 90.0) % 360.0));
        if let Some(b) = biome {
            self.r#static(INIT, "TerrainMeta", "BiomeAxisAngle", b);
        }
        if let Some(l) = loot {
            self.r#static(INIT, "TerrainMeta", "LootAxisAngle", l);
        }
    }

    /// `World.Config.PercentageBiomeJungle`, which no config file can carry (see `WorldConfig::loaded`).
    pub(super) fn jungle(&mut self, weight: f64) {
        self.r#static(INIT, "World", "Config.PercentageBiomeJungle", weight);
    }

    /// Every river's `PathList.Width`, built at the literal 8 by `GenerateRiverLayout`.
    pub(super) fn river_width(&mut self, width: f64) {
        self.r#static("GenerateRiverLayout:Process", "TerrainMeta", "Path.Rivers[].Width", width);
    }

    fn r#static(&mut self, after: &str, kind: &str, member: &str, value: f64) {
        let at = match self.statics.iter().position(|r| r.after == after && r.kind == kind) {
            Some(at) => at,
            None => {
                self.statics.push(StaticRule { after: after.to_string(), kind: kind.to_string(), set: Vec::new() });
                self.statics.len() - 1
            }
        };
        let set = &mut self.statics[at].set;
        set.retain(|(m, _)| m != member);
        set.push((member.to_string(), Value::Number(value)));
    }

    pub(super) fn finish(self) -> Overrides {
        let folder_where = |folder: &str| {
            if folder.is_empty() { Vec::new() } else { vec![("ResourceFolder".to_string(), Value::String(folder.to_string()))] }
        };
        let stages = self
            .stages
            .into_iter()
            .map(|(kind, folder, set)| StageRule { matching: folder_where(&folder), kind, set: set.into_iter().collect() })
            .collect();
        Overrides::new(stages, self.prefabs, self.statics)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Merge {
    /// Two members may set the field only to one value.
    Equal,
    /// The lower value wins (RustMaps `spacing`).
    Min,
}
