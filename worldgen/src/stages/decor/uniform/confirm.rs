use crate::terrain::context::Context;
use crate::prefab::envvolume;
use crate::stagekit::placer::{Counters, Prefab};
use crate::unity::quat::Quat;
use crate::unity::Vec3;

use super::probe::{Probe, Site};

/// The serial half of a site: the funnel its probe reached, then the gates that stay in the walk.
/// `Some` is a placement; `Err` is an environment volume the port cannot decide.
#[allow(clippy::too_many_arguments)]
pub(super) fn confirm(
    context: &Context,
    site: &Site,
    probe: &Probe,
    prefabs: &[Prefab],
    footprints: &[Option<crate::prefab::terrainfootprint::Footprint>],
    is_valid: &dyn Fn(Vec3) -> bool,
    scene: Option<&envvolume::Scene>,
    counters: &mut Counters,
) -> Result<Option<(Vec3, Quat, Vec3)>, String> {
    if matches!(probe, Probe::Pivot) {
        return Ok(None);
    }
    counters.apply_decor += 1;
    counters.apply_terrain_filters += 1;
    if matches!(probe, Probe::Filters) {
        return Ok(None);
    }
    counters.apply_terrain_anchors += 1;
    if matches!(probe, Probe::Anchors) {
        return Ok(None);
    }
    counters.apply_terrain_checks += 1;
    let Probe::Passed(pos, rot, scale) = *probe else { return Ok(None) };

    // ApplyWaterChecks is a constant pass here: no decor prefab in the game carries one, which
    // `placer::require_ported` pins.
    //
    // The rejection has to come BEFORE the placement record and before `terrainmodifier::apply_all`
    // — the game's reject means the next site reads UNMODIFIED maps, and getting that order wrong
    // yields a plausible-looking but wrong map.
    let prefab = &prefabs[site.index];
    counters.apply_env_volume_checks += 1;
    if let Some(scene) = scene {
        let clear = envvolume::apply(&prefab.env_checks, scene, pos, rot, scale)
            .map_err(|message| format!("{}: {message}", prefab.name))?;
        if !clear {
            return Ok(None);
        }
    }
    if !is_valid(pos) {
        return Ok(None);
    }
    // Build 288's gate, the LAST conjunct of the same `if` — unlike `PlaceCliffsUniform`, where it
    // sits in a nested one and a failure falls through to the next prefab. Here a failure is just
    // another rejected site, and the next site must read unmodified maps.
    if let Some(footprint) = footprints.get(site.index).and_then(Option::as_ref) {
        let map = crate::prefab::terrainfootprint::HeightMap { terrain: &context.terrain, height: &context.height };
        if !footprint.check(&map, pos, rot, scale) {
            return Ok(None);
        }
    }
    Ok(Some((pos, rot, scale)))
}
