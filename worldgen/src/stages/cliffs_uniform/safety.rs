//! Whether a search entry can outlive a placement, derived from the loaded rules.
//!
//! A search reads height (decor, anchors, checks) and, through the spawn filters, topology, splat,
//! biome and the placement map. A placement writes height through its footprint fill — tracked as
//! rectangles by the walk — and whatever its `TerrainModifier`s write. Speculation is exact only if
//! no modifier writes anything a search reads, and the decor leaves `pos.xz` where the read box
//! assumes it is. The pivot is not a search read: the walk re-tests it on the live maps.

use crate::prefab::decor_component::Decor;
use crate::prefab::spawnfilter::{SpawnFilter, ANY};
use crate::prefab::terrainmodifier::Kind;
use crate::stagekit::placer::{self, Prefab};
use crate::unity::Vec3;

use super::Instance;

/// What the searches' spawn filters can see.
#[derive(Default)]
struct Reads {
    topology: i32,
    reads_topology: bool,
    splat: bool,
    placement: bool,
}

impl Reads {
    fn add(&mut self, filter: &SpawnFilter, check_placement: bool) {
        self.placement |= check_placement;
        // The branch `SpawnFilter::factor` takes before it reads topology at all.
        let any = filter.topology_any;
        if any != 0 && (any != ANY || filter.topology_all != 0 || filter.topology_not != 0) {
            self.reads_topology = true;
            self.topology |= if any == ANY { 0 } else { any } | filter.topology_all | filter.topology_not;
        }
        self.splat |= filter.splat_type != 0 && filter.splat_type != ANY;
    }
}

/// `Ok` when every search entry stays exact across placements outside its read box; otherwise why
/// not, and the walk runs without speculation.
pub(super) fn check(instance: &Instance, prefabs: &[Prefab]) -> Result<(), String> {
    let mut reads = Reads::default();
    if instance.filter_mode & (placer::TERRAIN_ANCHOR_POINTS | placer::TERRAIN_CHECK_POINTS) != 0 {
        reads.add(&instance.filter, true);
    }
    for prefab in prefabs {
        for filter in &prefab.terrain_filters {
            reads.add(&filter.filter, filter.check_placement_map);
        }
    }
    for prefab in prefabs {
        for decor in prefab.decor.iter().take_while(|d| d.is_root) {
            match decor.kind {
                Decor::Scale { .. } | Decor::Rotate { .. } => {}
                Decor::Align { slope_offset, .. } if slope_offset == Vec3::default() => {}
                other => return Err(format!("{}: {other:?} can move the search off its read box", prefab.name)),
            }
        }
        for modifier in &prefab.modifiers {
            let seen = match modifier.kind {
                Kind::TopologyAdd(mask) => mask & reads.topology != 0,
                Kind::TopologySet(_) => reads.reads_topology,
                Kind::HeightAdd(_) | Kind::HeightRaise | Kind::HeightSet(_) => true,
                Kind::SplatSet(_) | Kind::SplatRemove(_) => reads.splat,
                Kind::PlacementBlocked => reads.placement,
                Kind::Carve => false,
            };
            if seen {
                return Err(format!("{}: {:?} writes a layer the search reads", prefab.name, modifier.kind));
            }
        }
    }
    Ok(())
}
