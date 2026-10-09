//! The speculative walk against the serial reference on a synthetic world that exercises every
//! invalidation the speculation has to get right: fills under cached reads, pivots that flip after a
//! placement stamps `Decor`, and sort orders that move between batch start and confirm.

use super::super::{place, Instance, Mode, Output};
use crate::math::mathx::float2short_mono;
use crate::prefab::decor_component::{Decor, DecorComponent};
use crate::prefab::spawnfilter::SpawnFilter;
use crate::prefab::terrain_checks::TerrainFilter;
use crate::prefab::terrainanchor::{AnchorMode, TerrainAnchor};
use crate::prefab::terrainfootprint::Footprint;
use crate::prefab::terrainmodifier::{Kind, Modifier};
use crate::runtime::par::Par;
use crate::stagekit::placer::{self, Prefab};
use crate::terrain::context::Context;
use crate::terrain::{Terrain, BIOME_CHANNELS, POSITION_Y, SPLAT_CHANNELS};
use crate::unity::quat::Quat;
use crate::unity::{slerp, v3};

const SIZE: u32 = 1000;
const CLIFF: i32 = 1 << 1;
const DECOR: i32 = 1 << 9;
const OCEAN: i32 = 1 << 7;

/// Rolling ground a few metres high, and bands of `Cliff` topology the pivot accepts.
fn world() -> Context {
    let terrain = Terrain::new(SIZE, POSITION_Y);
    let (hr, sr) = (terrain.height_res, terrain.splat_res);
    let height = (0..hr * hr)
        .map(|i| {
            let (x, z) = ((i % hr) as f32, (i / hr) as f32);
            float2short_mono(0.5 + 0.004 * (x / 13.0).sin() * (z / 17.0).cos() + 0.002 * (x / 5.0).cos())
        })
        .collect();
    let topology = (0..sr * sr)
        .map(|i| {
            let (x, z) = (i % sr, i / sr);
            let mut bits = if (x / 24 + z / 24) % 3 == 0 { CLIFF } else { 0 };
            if (x / 40) % 7 == 3 {
                bits |= OCEAN;
            }
            bits
        })
        .collect();
    let splat_cells = (sr * sr) as usize;
    Context {
        height,
        topology,
        biome: vec![0u8; splat_cells * BIOME_CHANNELS].into(),
        splat: vec![0u8; splat_cells * SPLAT_CHANNELS],
        placement: Some(vec![false; splat_cells]),
        water: None,
        alpha: None,
        terrain,
    }
}

fn anchor(x: f32, z: f32, radius: f32) -> TerrainAnchor {
    TerrainAnchor { extents: 1.5, offset: 0.5, radius, slope_scale: 1.0, world_position: v3(x, -0.2, z) }
}

fn prefab(id: u32, priority: i32, span: f32) -> Prefab {
    let decor = |kind| DecorComponent { kind, is_root: true };
    let filter = SpawnFilter { topology_not: OCEAN, ..SpawnFilter::default() };
    Prefab {
        id,
        name: format!("test/cliff_{id}"),
        local_rotation: Quat::euler(0.0, 0.0, 0.0),
        local_scale: v3(1.0, 1.0, 1.0),
        priority,
        decor: vec![
            decor(Decor::Scale { min: v3(0.8, 0.8, 0.8), max: v3(1.4, 1.4, 1.4) }),
            decor(Decor::Rotate { min: v3(0.0, -180.0, 0.0), max: v3(0.0, 180.0, 0.0) }),
            decor(Decor::Align { normal: 1.0, gradient: 1.0, slope_offset: v3(0.0, 0.0, 0.0), slope_scale: v3(1.0, 1.0, 1.0) }),
        ],
        terrain_filters: vec![TerrainFilter {
            world_position: v3(span, 0.0, 0.0),
            filter,
            check_placement_map: false,
            check_terrain_bounds: true,
            check_topology_radius: 3.0,
        }],
        terrain_anchors: vec![anchor(span, 0.0, 1.0), anchor(-span, 0.0, 0.0), anchor(0.0, span, 1.0), anchor(0.0, -span, 0.0)],
        terrain_checks: Vec::new(),
        modifiers: vec![
            Modifier { kind: Kind::TopologyAdd(DECOR), opacity: 1.0, radius: span, fade: 1.0, world_position: v3(0.0, 0.0, 0.0) },
            Modifier { kind: Kind::PlacementBlocked, opacity: 1.0, radius: span, fade: 1.0, world_position: v3(0.0, 0.0, 0.0) },
        ],
        has_unported_rules: false,
        env_checks: Vec::new(),
        socket_male: None,
        socket_female: None,
        has_place_cliff_parameters: false,
    }
}

/// A footprint that lifts the ground a metre above the anchored pivot, so fills land under the
/// reads of nearby cached searches.
fn footprint(half: f32) -> Footprint {
    Footprint {
        position: v3(0.0, 0.0, 0.0),
        rotation: Quat::euler(0.0, 0.0, 0.0),
        ring: vec![v3(-half, 0.0, -half), v3(half, 0.0, -half), v3(half, 0.0, half), v3(-half, 0.0, half)],
        center: v3(0.0, 0.0, 0.0),
        run_starts: Vec::new(),
        run_closed: Vec::new(),
        fill_offset: 1.0,
        max_fill: 2.0,
        reject_above_gap: 0.0,
        rim_width: 2.0,
        feather: 3.0,
        opacity: 1.0,
        fill_interior: true,
        max_tilt_degrees: 180.0,
    }
}

fn instance() -> Instance {
    Instance {
        filter: SpawnFilter { topology_any: CLIFF, topology_not: DECOR, ..SpawnFilter::default() },
        object_distance: 3.0,
        object_dithering: 1.0,
        anchor_mode: AnchorMode::MaximizeHeight,
        filter_mode: placer::PIVOT_POINT,
    }
}

fn run(mode: Mode) -> (Output, Context) {
    let prefabs = [prefab(1, 1, 6.0), prefab(2, 1, 3.0), prefab(3, 2, 4.5)];
    let footprints = [Some(footprint(5.0)), None, Some(footprint(3.0))];
    let mut context = world();
    let out = place(&mut context, slerp::Model::default(), true, &instance(), &prefabs, &footprints, 777, 4242, mode).unwrap();
    (out, context)
}

/// Placements and counters as text, so a mismatch prints the first differing line.
fn summary(out: &Output) -> String {
    let mut text = format!("{:?}\nseed {} skipped {}\n", out.counters, out.seed_out, out.sorts_skipped);
    for p in &out.placed {
        text.push_str(&format!("{} {:?} {:?} {:?}\n", p.prefab, p.pos, p.rot, p.scale));
    }
    text
}

#[test]
fn speculation_matches_the_serial_walk() {
    let (serial, serial_maps) = run(Mode::Serial);
    assert!(serial.counters.placed > 50, "the fixture placed {}, too few to exercise anything", serial.counters.placed);
    assert_ne!(serial_maps.height, world().height, "no fill landed, so no entry could go stale");

    for threads in [1, 4] {
        let (fast, fast_maps) = run(Mode::Speculative(Par::new(threads)));
        assert_eq!(fast.speculated, Ok(()), "safety refused the fixture, so nothing was speculated");
        assert_eq!(summary(&fast), summary(&serial), "threads {threads}");
        assert!(fast_maps.height == serial_maps.height, "height differs at threads {threads}");
        assert!(fast_maps.topology == serial_maps.topology, "topology differs at threads {threads}");
        assert!(fast_maps.placement == serial_maps.placement, "placement differs at threads {threads}");
        assert!(fast.speculation.stale > 0, "no cached entry went stale, so invalidation is untested");
    }
}

/// The control: a modifier that writes what a filter reads must turn speculation off.
#[test]
fn a_modifier_writing_a_filtered_bit_refuses_speculation() {
    let mut prefabs = vec![prefab(1, 1, 6.0)];
    prefabs[0].modifiers.push(Modifier {
        kind: Kind::TopologyAdd(OCEAN),
        opacity: 1.0,
        radius: 2.0,
        fade: 1.0,
        world_position: v3(0.0, 0.0, 0.0),
    });
    assert!(super::super::safety::check(&instance(), &prefabs).is_err());
    assert!(super::super::safety::check(&instance(), &[prefab(1, 1, 6.0)]).is_ok());
}
