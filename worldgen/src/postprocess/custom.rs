//! `customPrefab`: RustMaps' upload is a RustEdit `.map` holding a modified copy of a stock monument
//! — "Custom prefabs require the map to contain the original Rust monument" (RustMaps guide, see
//! docs/guides/CUSTOM-POSTPROCESS.md). The stock monument in that map is the anchor; every other
//! prefab within `margin` of its footprint is the custom content, and is re-placed around each
//! target monument with the anchor-to-target rigid transform.
//!
//! Only prefabs move. The donor's terrain, paths and RustEdit extra layers (IO, NPC data) do not;
//! a target whose id differs from the anchor's (another variant of the same monument) is skipped,
//! because the content was laid out against the anchor's geometry.

use crate::formats::mapfile::{self, PrefabData, Vector, WorldData};
use crate::unity::quat::Quat;
use crate::unity::v3;

use super::catalog::Catalog;
use super::geom::anchors;
use super::ops::CustomPrefab;

pub struct Donor {
    pub anchor: PrefabData,
    pub members: Vec<PrefabData>,
}

pub struct Placed {
    /// Indices into `world.prefabs` of the targets that received the content.
    pub targets: Vec<usize>,
    /// Targets skipped because their prefab id is not the anchor's.
    pub skipped: Vec<(usize, u32)>,
    pub added: usize,
}

pub fn donor(catalog: &Catalog, rule: &CustomPrefab) -> Result<Donor, String> {
    let bytes = std::fs::read(&rule.map).map_err(|e| format!("{}: {e}", rule.map.display()))?;
    let map = mapfile::read(&bytes).map_err(|e| format!("{}: {e}", rule.map.display()))?;
    let found = anchors(&map.world, catalog, &rule.target);
    let [(index, footprint)] = found.as_slice() else {
        return Err(format!(
            "{}: want exactly one stock monument matching {:?}, found {}",
            rule.map.display(), rule.target, found.len()
        ));
    };
    let members = map.world.prefabs.iter().enumerate()
        .filter(|(i, p)| i != index && footprint.distance(p.position.x as f64, p.position.z as f64) <= rule.margin as f64)
        .map(|(_, p)| p.clone())
        .collect();
    Ok(Donor { anchor: map.world.prefabs[*index].clone(), members })
}

pub fn apply(world: &mut WorldData, catalog: &Catalog, donor: &Donor, target: &str) -> Placed {
    let mut placed = Placed { targets: Vec::new(), skipped: Vec::new(), added: 0 };
    let mut added = Vec::new();
    for (index, _) in anchors(world, catalog, target) {
        let host = &world.prefabs[index];
        if host.id != donor.anchor.id {
            placed.skipped.push((index, host.id));
            continue;
        }
        added.extend(donor.members.iter().map(|m| transform(&donor.anchor, host, m)));
        placed.targets.push(index);
    }
    placed.added = added.len();
    world.prefabs.extend(added);
    placed
}

fn rotation(v: Vector) -> Quat {
    Quat::euler(v.x, v.y, v.z)
}

/// `member` placed relative to `host` as it sat relative to `anchor`.
pub fn transform(anchor: &PrefabData, host: &PrefabData, member: &PrefabData) -> PrefabData {
    let (qa, qh) = (rotation(anchor.rotation), rotation(host.rotation));
    let swing = qh.mul(qa.inverse());
    let rel = v3(
        member.position.x - anchor.position.x,
        member.position.y - anchor.position.y,
        member.position.z - anchor.position.z,
    );
    let offset = swing.rotate(rel);
    let euler = swing.mul(rotation(member.rotation)).euler_angles();
    PrefabData {
        category: member.category.clone(),
        id: member.id,
        position: Vector {
            x: host.position.x + offset.x,
            y: host.position.y + offset.y,
            z: host.position.z + offset.z,
        },
        rotation: Vector { x: euler.x, y: euler.y, z: euler.z },
        scale: member.scale,
    }
}
