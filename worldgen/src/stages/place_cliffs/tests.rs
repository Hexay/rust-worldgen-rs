//! `PlaceCliffs`'s half of the build-288 `TerrainFootprint` gate.
//!
//! The other placers are covered by the corpus. **No prefab in a `cliff_coastal*` folder carries a
//! footprint in the shipped data**, so the corpus cannot exercise this branch; these tests
//! synthesise the carrier the game does not ship yet.
//!
//! Both tests are control-first: the assertion that matters is preceded by one that fails if the
//! fixture stopped reaching the gate at all. A dart that gets rejected by an unrelated filter would
//! otherwise satisfy "nothing was placed" and "nothing was raised" for the wrong reason.

use super::*;
use crate::terrain::context::Context;
use crate::stagekit::placer::Prefab;
use crate::unity::quat::Quat;
use crate::unity::slerp;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::math::mathx::float2short_mono;
use crate::terrain::{Terrain, BIOME_CHANNELS, POSITION_Y, SPLAT_CHANNELS};
use crate::prefab::terrainanchor::AnchorMode;
use crate::prefab::terrainfootprint::Footprint;
use crate::unity::{self, v3};

const SIZE: u32 = 1000;
const SEED: u32 = 12345;
const WORLD_SEED: u32 = 12345;

/// Ground pinned at normalised 0, which is 500 m below the ring's plane in a box spanning
/// -500..500. Every interior texel therefore wants a 500 m lift, so a footprint with any finite
/// `RejectAboveGap` rejects and one with `MaxFill` room visibly raises.
fn world() -> Context {
    let terrain = Terrain::new(SIZE, POSITION_Y);
    let height_cells = (terrain.height_res * terrain.height_res) as usize;
    let splat_cells = (terrain.splat_res * terrain.splat_res) as usize;
    Context {
        height: vec![float2short_mono(0.0); height_cells],
        topology: vec![0i32; splat_cells],
        biome: vec![0u8; splat_cells * BIOME_CHANNELS].into(),
        splat: vec![0u8; splat_cells * SPLAT_CHANNELS],
        placement: None,
        water: None,
        alpha: None,
        terrain,
    }
}

/// Two sockets, because `with_both_sockets` is the dart pool and a prefab missing either is never
/// drawn. They are distinct points so the chain cannot attach a child on top of its parent.
/// The rotation the dart composes is `look_rotation_forced_up(normal, UP) * local_rotation`, and on
/// this fixture's flat ground the facing half points *forward along the surface normal* — straight
/// up. That lays the footprint on its side, and a footprint whose plane normal is horizontal exits
/// `for_each_band_texel` at the `normal.y.abs() < 0.0001` guard without visiting a texel, measuring
/// a zero gap and passing every check. Cancelling the facing here is what makes the gate reachable
/// at all; it is a property of the fixture's flat ground, not of the placer.
fn upright() -> Quat {
    crate::unity::lookrotation::look_rotation_forced_up(unity::UP, unity::UP).inverse()
}

fn prefab() -> Prefab {
    Prefab {
        id: 1,
        name: "test/cliff".into(),
        local_rotation: upright(),
        local_scale: v3(1.0, 1.0, 1.0),
        priority: 0,
        decor: Vec::new(),
        terrain_filters: Vec::new(),
        terrain_anchors: Vec::new(),
        terrain_checks: Vec::new(),
        modifiers: Vec::new(),
        has_unported_rules: false,
        env_checks: Vec::new(),
        socket_male: Some(v3(1.0, 0.0, 0.0)),
        socket_female: Some(v3(-1.0, 0.0, 0.0)),
        has_place_cliff_parameters: false,
    }
}

/// Every gate but the footprint one set to pass, so the footprint is the only thing that can decide
/// a dart. `repeat.cutoff_slope` is 89 against flat ground, which rejects every chain child — the
/// chain is not what these tests are about and an unbounded one would dominate the run.
fn instance() -> Instance {
    Instance {
        filter: SpawnFilter::default(),
        retry_multiplier: 1,
        cutoff_slope_initial: 0,
        min_terrain_height: -1000,
        max_terrain_height: 1000,
        min_cliff_height: -1000,
        max_cliff_height: 1000,
        min_cliff_scale: 1.0,
        max_cliff_scale: 1.0,
        anchor_mode_initial: AnchorMode::MinimizeError,
        filter_mode_initial: 0,
        repeat: cliff_chain::Repeat {
            cutoff_slope: 89,
            min_terrain_height: -1000,
            max_terrain_height: 1000,
            min_cliff_height: -1000,
            max_cliff_height: 1000,
            min_cliff_scale: 1.0,
            max_cliff_scale: 1.0,
            anchor_mode: AnchorMode::MinimizeError,
            filter_mode: 0,
            target_count: 1,
            target_length: 1,
        },
    }
}

fn footprint(reject_above_gap: f32) -> Footprint {
    Footprint {
        position: v3(0.0, 0.0, 0.0),
        rotation: Quat::euler(0.0, 0.0, 0.0),
        // The ring's own y is irrelevant to the gap: the fill plane is defined by `center` and the
        // rotated normal, and the ring only sweeps the band's footprint in xz. `FillOffset` is the
        // knob that lifts the plane off the pivot, and a placer anchors `pos.y` to the terrain — so
        // without it the plane lands exactly on the ground and the gap is identically zero.
        ring: vec![
            v3(-5.0, 0.0, -5.0),
            v3(5.0, 0.0, -5.0),
            v3(5.0, 0.0, 5.0),
            v3(-5.0, 0.0, 5.0),
        ],
        center: v3(0.0, 0.0, 0.0),
        run_starts: Vec::new(),
        run_closed: Vec::new(),
        fill_offset: 50.0,
        max_fill: 400.0,
        reject_above_gap,
        rim_width: 2.0,
        feather: 3.0,
        opacity: 1.0,
        fill_interior: true,
        // 180, not the shipped 35. `PlaceCliffs` orients a cliff with forward = the surface normal,
        // so on the flat ground this fixture uses the prefab comes out rotated a quarter turn and
        // the footprint reads inactive — and an inactive footprint measures a zero gap, so it always
        // passes. That would make both tests below vacuous. The tilt gate has its own test in
        // `terrainfootprint::tests`; these are about whether the gate is wired into this placer.
        max_tilt_degrees: 180.0,
    }
}

fn run(footprints: &[Option<Footprint>], context: &mut Context) -> Output {
    let prefabs = [prefab()];
    place(
        context,
        slerp::Model::default(),
        true,
        &instance(),
        &prefabs,
        footprints,
        SEED,
        WORLD_SEED,
        None,
    )
    .unwrap()
}

#[test]
fn an_unported_prefab_is_refused_not_placed() {
    let mut overriding = prefab();
    overriding.has_place_cliff_parameters = true;
    let mut context = world();
    let refused =
        place(&mut context, slerp::Model::default(), true, &instance(), &[overriding], &[], SEED, WORLD_SEED, None);
    assert!(refused.is_err_and(|message| message.contains("PlaceCliffParameters")));
    assert_eq!(context.height, control_ground(), "a refused run still touched the ground");
}

/// The gate is a conjunct of the accept condition, so a rejected dart places nothing **and** builds
/// no chain. With no footprint (an empty slice) the dart must still place.
#[test]
fn a_rejecting_footprint_stops_the_dart() {
    let mut control = world();
    let placed = run(&[], &mut control).counters.placed;
    assert!(placed > 0, "the control placed nothing, so a zero below proves nothing");

    let mut gated = world();
    let out = run(&[Some(footprint(1.0))], &mut gated);
    assert_eq!(out.counters.placed, 0, "the footprint gate did not reject");
    assert_eq!(gated.height, control_ground(), "a rejected placement still touched the ground");
}

/// `RejectAboveGap = 0` is every footprint the game ships: the check passes unconditionally and the
/// fill still runs. Without the fill wired on this path the map comes back untouched.
#[test]
fn an_accepted_footprint_still_fills() {
    let mut ungated = world();
    run(&[], &mut ungated);
    assert_eq!(
        ungated.height,
        control_ground(),
        "the prefab carries no TerrainModifier, so only a fill can move this ground"
    );

    let mut filled = world();
    let out = run(&[Some(footprint(0.0))], &mut filled);
    assert!(out.counters.placed > 0, "nothing was placed, so nothing could have filled");
    assert!(
        filled.height.iter().zip(control_ground()).any(|(after, before)| *after > before),
        "the fill is not wired into PlaceCliffs"
    );
    assert!(
        filled.height.iter().zip(control_ground()).all(|(after, before)| *after >= before),
        "the fill lowered ground, which RaiseHeight's Max cannot do"
    );
}

fn control_ground() -> Vec<i16> {
    world().height
}

/// The fixture's own premise, pinned so a later change cannot quietly make the two tests above
/// vacuous. Each of these alone is enough to make a footprint measure a zero gap and pass
/// everything: the plane must be upright, it must sit above
/// the anchored ground, and the lift comes from `FillOffset` rather than from the ring's own y.
#[test]
fn the_fixture_actually_reaches_the_gate() {
    let w = world();
    let rot = crate::unity::lookrotation::look_rotation_forced_up(unity::UP, unity::UP).mul(upright());
    assert_eq!(rot.rotate(v3(0.0, 1.0, 0.0)).y, 1.0, "the footprint's plane is not upright");

    let map = crate::prefab::terrainfootprint::HeightMap { terrain: &w.terrain, height: &w.height };
    let ground = v3(0.0, w.terrain.position.y, 0.0);
    let gap = footprint(1.0).measure_gap(&map, ground, rot, v3(1.0, 1.0, 1.0));
    assert!(gap > 1.0, "a placement on this ground measures a {gap} m gap, so nothing can reject");
}
