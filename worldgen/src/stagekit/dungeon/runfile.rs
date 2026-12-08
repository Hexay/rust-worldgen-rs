//! `dungeon.json`'s `GenerateDungeonGrid` record — the entrances as the stage found them — plus the
//! monument positions the stage's `FindClosest` measures to.
//!
//! `dungeonVolume`, `gridLink` and the per-connect `position` are absent from older captures.
//! Without them phase 2 cannot run at all, and every later phase is downstream of it — so every one
//! of them is a hard error rather than a default. A
//! grid stage that ran on empty inputs would place nothing and then agree with every layer it did
//! not need to touch, which PORT-STATUS §C already counts as a worthless pass.

use std::path::Path;

use crate::formats::json::{self, Value};
use crate::unity::gjk::{Bounds, Obb};
use crate::unity::quat::Quat;
use crate::unity::Vec3;

use crate::stagekit::dungeon::grid_dump::{grid_link, quaternion, vec3, volume, GridLink, Volume};

/// One `DungeonGridInfo` on `TerrainMeta.Path.DungeonGridEntrances`, as the stage found it.
#[derive(Clone, Debug)]
pub(crate) struct Entrance {
    pub(crate) name: String,
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    /// Every child `TerrainPathConnect` as `(Type, transform.position)`, in
    /// `GetComponentsInChildren` order. The stage filters on `Type != ConnectionType` with a
    /// `continue`, so the whole list is kept and the filter applied at the call site — the dump's
    /// pre-filtered `tunnelConnects` is deliberately not used, since it hard-codes one type.
    ///
    /// The position is a **world** position, dumped rather than composed from `$rootPosition`, which
    /// PORT-STATUS §D.1 shows to be a 1-ulp gamble.
    pub(crate) path_connects: Vec<(String, Vec3)>,
    pub(crate) volume: Volume,
    pub(crate) link: GridLink,
}

/// One `DungeonGridBlocker` on `TerrainMeta.Path.DungeonGridBlockers` (new in 27148878), holding
/// exactly what its `GetBounds()` reads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Blocker {
    pub(crate) position: Vec3,
    pub(crate) rotation: Quat,
    pub(crate) lossy_scale: Vec3,
    pub(crate) bounds: Bounds,
}

impl Blocker {
    /// `new OBB(transform.position, transform.lossyScale, transform.rotation, bounds)`.
    pub(crate) fn obb(&self) -> Obb {
        Obb::new(self.position, self.lossy_scale, self.rotation, self.bounds)
    }
}

pub(crate) struct Run {
    pub(crate) tunnel_folder: String,
    pub(crate) station_folder: String,
    pub(crate) upwards_folder: String,
    pub(crate) transition_folder: String,
    pub(crate) link_folder: String,
    pub(crate) entrances: Vec<Entrance>,
    pub(crate) blockers: Vec<Blocker>,
}

pub(crate) fn read_run(path: &Path) -> Result<Run, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let parsed = json::parse(&text)?;
    let entry = parsed
        .array()
        .iter()
        .find(|e| e.get("class").and_then(Value::string) == Some("GenerateDungeonGrid"))
        .ok_or("dungeon.json holds no GenerateDungeonGrid record")?;

    let text_of = |key: &str| entry.get(key).and_then(Value::string).unwrap_or_default().to_string();
    Ok(Run {
        tunnel_folder: text_of("tunnelFolder"),
        station_folder: text_of("stationFolder"),
        upwards_folder: text_of("upwardsFolder"),
        transition_folder: text_of("transitionFolder"),
        link_folder: text_of("linkFolder"),
        entrances: entry
            .get("entrances")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .map(entrance)
            .collect::<Result<_, _>>()?,
        // Absent before 27148878, which had no DungeonGridBlocker — empty is that build's answer.
        blockers: entry
            .get("blockers")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .map(blocker)
            .collect::<Result<_, _>>()?,
    })
}

fn blocker(entry: &Value) -> Result<Blocker, String> {
    let missing = |what: &str| format!("a dungeon.json blocker has no {what}");
    Ok(Blocker {
        position: vec3(entry.get("position")).ok_or_else(|| missing("position"))?,
        rotation: quaternion(entry.get("rotation")).ok_or_else(|| missing("rotation"))?,
        lossy_scale: vec3(entry.get("lossyScale")).ok_or_else(|| missing("lossyScale"))?,
        bounds: Bounds::from_size(
            vec3(entry.get("boundsCenter")).ok_or_else(|| missing("boundsCenter"))?,
            vec3(entry.get("boundsSize")).ok_or_else(|| missing("boundsSize"))?,
        ),
    })
}

/// `TerrainMeta.Path.Monuments`' transform positions, in list order.
///
/// Read straight out of `landmarks.json` rather than through [`crate::stagekit::monument::landmarks::read`], which
/// returns `obbBounds` — `FindClosest` measures to `monument.transform.position`, and the two differ
/// by the bounds centre.
pub(crate) fn monument_positions(path: &Path) -> Result<Vec<Vec3>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    json::parse(&text)?
        .get("monuments")
        .map(Value::array)
        .unwrap_or_default()
        .iter()
        .map(|m| vec3(m.get("position")).ok_or_else(|| "monument without a position".to_string()))
        .collect()
}

fn entrance(entry: &Value) -> Result<Entrance, String> {
    let name = entry.get("name").and_then(Value::string).unwrap_or_default().to_string();
    let missing =
        |what: &str| format!("entrance {name} has no {what} — re-capture with the grid dump");
    Ok(Entrance {
        position: vec3(entry.get("position")).ok_or_else(|| missing("position"))?,
        rotation: quaternion(entry.get("rotation")).ok_or_else(|| missing("rotation"))?,
        path_connects: entry
            .get("pathConnects")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .map(|c| {
                let kind = c.get("type").and_then(Value::string).unwrap_or_default().to_string();
                let at = vec3(c.get("position")).ok_or_else(|| missing("a pathConnect position"))?;
                Ok((kind, at))
            })
            .collect::<Result<_, String>>()?,
        volume: volume(entry.get("dungeonVolume")).ok_or_else(|| missing("dungeonVolume"))?,
        link: grid_link(entry.get("gridLink")).ok_or_else(|| missing("gridLink"))?,
        name,
    })
}
