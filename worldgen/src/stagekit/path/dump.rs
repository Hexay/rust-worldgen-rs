//! Reading the probe's per-stage path dump, and diffing a ported layout stage against it.
//!
//! The counterpart to `probe/PathDump.cs`: `paths.json` is the manifest, `paths.bin` the raw
//! float32 nodes (points then tangents per path, in manifest order).

use std::fs;
use std::path::Path;

use crate::stagekit::path::{PathInterpolator, PathList};
use crate::unity::{v3, Vec3};

mod compare;

pub use compare::diff;

pub struct Entry {
    pub name: String,
    pub(crate) count: usize,
    pub(crate) has_tangents: bool,
    pub points: Vec<Vec3>,
    pub(crate) tangents: Vec<Vec3>,
    pub(crate) procgen: Procgen,
}

/// `PathList.ProcgenStartNode` as the costmap cells it links, which no other part of the dump can
/// recover: `paths.bin` records the path after `Smoothen` and `Resample`.
///
/// `Unrecorded` — a dump written before `PathDump.cs` carried the field — is deliberately distinct
/// from `Absent`. A path that genuinely has no chain contributes nothing to the next road stage's
/// seed set; a path whose chain simply was not captured would silently contribute nothing too, and
/// that is a wrong answer rather than a missing one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Procgen {
    Unrecorded,
    Absent,
    Nodes(Vec<[i32; 2]>),
}

pub fn read(dir: &Path, kind: &str) -> Result<Vec<Entry>, String> {
    let manifest = fs::read_to_string(dir.join("paths.json"))
        .map_err(|e| format!("{}: {e}", dir.join("paths.json").display()))?;
    if manifest.contains("\"nodes\"") {
        return Ok(read_inline(&manifest, kind));
    }
    let blob = fs::read(dir.join("paths.bin"))
        .map_err(|e| format!("{}: {e}", dir.join("paths.bin").display()))?;

    let mut entries = Vec::new();
    for object in manifest.split("},") {
        let (Some(entry_kind), Some(name), Some(offset), Some(count)) = (
            text(object, "kind"),
            text(object, "name"),
            number(object, "offset"),
            number(object, "count"),
        ) else {
            continue;
        };
        if entry_kind != kind {
            continue;
        }

        let has_tangents = object.contains("\"hasTangents\": true");
        let count = count as usize;
        let start = offset as usize;
        let points = vectors(&blob, start, count)?;
        let tangents = if has_tangents {
            vectors(&blob, start + count * 12, count)?
        } else {
            Vec::new()
        };

        entries.push(Entry {
            name,
            count,
            has_tangents,
            points,
            tangents,
            procgen: procgen(object),
        });
    }
    Ok(entries)
}

/// The world dump's own `paths.json`, which carries its nodes inline instead of in a companion
/// blob. Traces taken before `PathDump.cs` existed have only this form, and it is the only river
/// ground truth for them.
fn read_inline(manifest: &str, kind: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    for object in manifest.split("\"name\": \"").skip(1) {
        let name = object.split('"').next().unwrap_or_default().to_string();
        if !name.starts_with(kind) {
            continue;
        }
        let Some(nodes) = object.split("\"nodes\": [").nth(1).and_then(|n| n.split(']').next())
        else {
            continue;
        };
        let scalars: Vec<f32> = nodes
            .split(':')
            .skip(1)
            .filter_map(|field| field.trim_start().split([',', '\n', '}']).next())
            .filter_map(|value| value.trim().parse().ok())
            .collect();
        let points: Vec<Vec3> = scalars.as_chunks::<3>().0.iter().map(|&[x, y, z]| v3(x, y, z)).collect();
        entries.push(Entry {
            name,
            count: points.len(),
            has_tangents: false,
            points,
            tangents: Vec::new(),
            procgen: Procgen::Unrecorded,
        });
    }
    entries
}

fn vectors(blob: &[u8], offset: usize, count: usize) -> Result<Vec<Vec3>, String> {
    let end = offset + count * 12;
    if end > blob.len() {
        return Err(format!("paths.bin is {} bytes, need {end}", blob.len()));
    }
    Ok(blob[offset..end]
        .as_chunks::<12>()
        .0
        .iter()
        .map(|c| v3(f32_at(c, 0), f32_at(c, 4), f32_at(c, 8)))
        .collect())
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Every path of `kind` as a fully-populated [`PathList`] — nodes from the blob, carve parameters
/// from the manifest.
///
/// [`read`] surfaces only the nodes; every path-consuming stage needs the full set, so it is read here.
///
/// A boundary with no `paths.json` reads as no paths rather than as an error: size 1000 generates
/// no rivers or rails, and the probe writes no dump for a world with nothing to dump.
pub(crate) fn read_lists(dir: &Path, kind: &str) -> Result<Vec<PathList>, String> {
    if !dir.join("paths.json").exists() {
        return Ok(Vec::new());
    }
    let manifest = fs::read_to_string(dir.join("paths.json"))
        .map_err(|e| format!("{}: {e}", dir.join("paths.json").display()))?;
    let entries = read(dir, kind)?;

    // The manifest objects of this kind, in the same order `read` returned them.
    let objects: Vec<&str> = manifest
        .split("},")
        .filter(|object| text(object, "kind").as_deref() == Some(kind))
        .collect();
    if objects.len() != entries.len() {
        return Err(format!(
            "{} has {} {kind} manifest records but {} node blocks",
            dir.join("paths.json").display(),
            objects.len(),
            entries.len()
        ));
    }

    Ok(entries
        .into_iter()
        .zip(objects)
        .map(|(entry, object)| {
            let mut path = PathInterpolator::new(entry.points);
            path.tangents = entry.tangents;
            // `circular` is scene state the interpolator cannot rederive — a ring's closing node is
            // a copy of its head, and `Resample` does not recompute the flag.
            path.circular = flag(object, "circular");
            if let Some(length) = float(object, "length") {
                path.length = length;
            }
            PathList {
                name: entry.name,
                path,
                spline: flag(object, "spline"),
                start: flag(object, "start"),
                end: flag(object, "end"),
                width: float(object, "width").unwrap_or(0.0),
                inner_padding: float(object, "innerPadding").unwrap_or(0.0),
                outer_padding: float(object, "outerPadding").unwrap_or(0.0),
                inner_fade: float(object, "innerFade").unwrap_or(0.0),
                outer_fade: float(object, "outerFade").unwrap_or(0.0),
                random_scale: float(object, "randomScale").unwrap_or(0.0),
                mesh_offset: float(object, "meshOffset").unwrap_or(0.0),
                terrain_offset: float(object, "terrainOffset").unwrap_or(0.0),
                splat: number(object, "splat").unwrap_or(0) as i32,
                topology: number(object, "topology").unwrap_or(0) as i32,
                // A snapshot manifest does not record it — `Snapshots` never wrote the field — so
                // this is 0 on every path read from a boundary. That is why [`hierarchy_by_name`]
                // still exists and still reads the run-level dump: do not read this 0 as "ring".
                hierarchy: number(object, "hierarchy").unwrap_or(0) as i32,
            }
        })
        .collect())
}

/// `PathList.Hierarchy` by path name — 0 for the ring, 1 for a trunk, 2 and up for a minor road.
///
/// Read from the **run-level** `paths.json`, not from a snapshot: `Snapshots` does not write the
/// field, and `PlaceRoadObjects` skips every road from 2 up, so defaulting it to 0 spawns telephone
/// poles down every lane. It is safe to take from the end of the run — hierarchy is assigned once,
/// by the layout stage, and never revised — and path names are stable across the whole pipeline.
pub fn hierarchy_by_name(trace: &Path) -> Result<std::collections::HashMap<String, i32>, String> {
    let path = trace.join("paths.json");
    // Parsed properly rather than with the split-on-"}," scanner the snapshot manifests use: this
    // file is Newtonsoft's indented output and its records do not end on that token.
    let manifest = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = crate::formats::json::parse(&manifest).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut result = std::collections::HashMap::new();
    for record in root.array() {
        if let (Some(name), Some(hierarchy)) = (
            record.get("name").and_then(crate::formats::json::Value::string),
            record.get("hierarchy").and_then(crate::formats::json::Value::i64),
        ) {
            result.insert(name.to_string(), hierarchy as i32);
        }
    }
    if result.is_empty() {
        return Err(format!(
            "{} records no hierarchy — PlaceRoadObjects cannot tell a trunk road from a lane",
            path.display()
        ));
    }
    Ok(result)
}

/// The manifest's `procgenNodes`, a flat array of `[x, y]` pairs. No object nests inside it, which
/// is why the `"},"` split around it stays valid.
fn procgen(object: &str) -> Procgen {
    let Some(rest) = object.split_once("\"procgenNodes\":").map(|(_, rest)| rest.trim_start())
    else {
        return Procgen::Unrecorded;
    };
    let Some(body) = rest.strip_prefix('[') else { return Procgen::Absent };
    let mut nodes = Vec::new();
    for pair in body.split('[').skip(1) {
        let mut numbers = pair
            .split(']')
            .next()
            .unwrap_or_default()
            .split(',')
            .filter_map(|value| value.trim().parse().ok());
        match (numbers.next(), numbers.next()) {
            (Some(x), Some(y)) => nodes.push([x, y]),
            _ => return Procgen::Unrecorded,
        }
    }
    Procgen::Nodes(nodes)
}

fn flag(object: &str, key: &str) -> bool {
    object.contains(&format!("\"{key}\": true"))
}

/// Signed, unlike [`number`] — `terrainOffset` and `meshOffset` are routinely negative.
fn float(object: &str, key: &str) -> Option<f32> {
    let rest = object.split_once(&format!("\"{key}\": "))?.1;
    let literal: String = rest
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == 'e' || *c == 'E' || *c == '+')
        .collect();
    literal.parse().ok()
}

fn text(object: &str, key: &str) -> Option<String> {
    let rest = object.split_once(&format!("\"{key}\": \""))?.1;
    Some(rest.split_once('"')?.0.to_string())
}

fn number(object: &str, key: &str) -> Option<i64> {
    let rest = object.split_once(&format!("\"{key}\": "))?.1;
    let digits: String = rest.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests;
