//! The three serialised object descriptions a `Place*Objects` stage carries, as `stages.jsonl`
//! spells them.

use crate::formats::json::Value;
use crate::prefab::spawnfilter::SpawnFilter;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Placement {
    Center,
    Side,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    Both,
    Left,
    Right,
    Any,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Alignment {
    None,
    Neighbor,
    Forward,
    Inward,
}

pub(crate) struct BasicObject {
    pub(crate) folder: String,
    pub(crate) filter: SpawnFilter,
    pub(crate) placement: Placement,
    pub(crate) align_to_normal: bool,
    pub(crate) height_to_terrain: bool,
    pub(crate) offset: f32,
}

pub(crate) struct SideObject {
    pub(crate) folder: String,
    pub(crate) filter: SpawnFilter,
    pub(crate) side: Side,
    pub(crate) alignment: Alignment,
    pub(crate) density: f32,
    pub(crate) distance: f32,
    pub(crate) offset: f32,
}

pub(crate) struct PathObject {
    pub(crate) folder: String,
    pub(crate) filter: SpawnFilter,
    pub(crate) alignment: Alignment,
    pub(crate) density: f32,
    pub(crate) distance: f32,
    pub(crate) dithering: f32,
}

pub(crate) fn basics(value: Option<&Value>) -> Result<Vec<BasicObject>, String> {
    each(value, |entry| {
        Ok(BasicObject {
            folder: folder(entry),
            filter: super::filter_of(entry.get("Filter"))?,
            placement: match text(entry, "Placement") {
                "Side" => Placement::Side,
                _ => Placement::Center,
            },
            align_to_normal: flag(entry, "AlignToNormal", true),
            height_to_terrain: flag(entry, "HeightToTerrain", true),
            offset: number(entry, "Offset", 0.0),
        })
    })
}

pub(crate) fn sides(value: Option<&Value>) -> Result<Vec<SideObject>, String> {
    each(value, |entry| {
        Ok(SideObject {
            folder: folder(entry),
            filter: super::filter_of(entry.get("Filter"))?,
            side: match text(entry, "Side") {
                "Left" => Side::Left,
                "Right" => Side::Right,
                "Any" => Side::Any,
                _ => Side::Both,
            },
            alignment: alignment(entry),
            density: number(entry, "Density", 1.0),
            distance: number(entry, "Distance", 25.0),
            offset: number(entry, "Offset", 2.0),
        })
    })
}

pub(crate) fn paths(value: Option<&Value>) -> Result<Vec<PathObject>, String> {
    each(value, |entry| {
        Ok(PathObject {
            folder: folder(entry),
            filter: super::filter_of(entry.get("Filter"))?,
            alignment: alignment(entry),
            density: number(entry, "Density", 1.0),
            distance: number(entry, "Distance", 5.0),
            dithering: number(entry, "Dithering", 5.0),
        })
    })
}

fn each<T>(
    value: Option<&Value>,
    mut make: impl FnMut(&Value) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    value.map(Value::array).unwrap_or(&[]).iter().map(&mut make).collect()
}

fn alignment(entry: &Value) -> Alignment {
    match text(entry, "Alignment") {
        "Neighbor" => Alignment::Neighbor,
        "Forward" => Alignment::Forward,
        "Inward" => Alignment::Inward,
        _ => Alignment::None,
    }
}

fn folder(entry: &Value) -> String {
    entry.get("Folder").and_then(Value::string).unwrap_or_default().to_string()
}

fn text<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry.get(key).and_then(Value::string).unwrap_or_default()
}

fn number(entry: &Value, key: &str, fallback: f32) -> f32 {
    entry.get(key).and_then(Value::f32).unwrap_or(fallback)
}

fn flag(entry: &Value, key: &str, fallback: bool) -> bool {
    match entry.get(key) {
        Some(Value::Bool(b)) => *b,
        _ => fallback,
    }
}
