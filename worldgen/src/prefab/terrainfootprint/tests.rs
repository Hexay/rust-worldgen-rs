use super::*;
use crate::terrain::{Terrain, POSITION_Y};

fn footprint(ring: Vec<Vec3>, run_starts: Vec<i32>, run_closed: Vec<bool>) -> Footprint {
    Footprint {
        position: v3(0.0, 0.0, 0.0),
        rotation: Quat::euler(0.0, 0.0, 0.0),
        ring,
        center: v3(0.0, 0.0, 0.0),
        run_starts,
        run_closed,
        fill_offset: 0.0,
        max_fill: 4.0,
        reject_above_gap: 0.0,
        rim_width: 2.0,
        feather: 3.0,
        opacity: 1.0,
        fill_interior: true,
        max_tilt_degrees: 35.0,
    }
}

fn square() -> Vec<Vec3> {
    vec![
        v3(-5.0, 0.0, -5.0),
        v3(5.0, 0.0, -5.0),
        v3(5.0, 0.0, 5.0),
        v3(-5.0, 0.0, 5.0),
    ]
}

/// `1 - 1/3`: stepped in f32 the quotient rounds first and lands an ulp low.
#[test]
fn the_feather_falloff_narrows_once() {
    let falloff = raster::feather_falloff(1.0, 3.0);
    assert_eq!(falloff.to_bits(), 0.6666666865348816f32.to_bits());
    assert_ne!(falloff.to_bits(), (1.0f32 - 1.0f32 / 3.0f32).to_bits(), "control: the f32 spelling must differ");
}

/// `GetRun` with no `RunStarts` is ONE run over the whole ring, closed — not zero runs. An
/// `is_empty()` guard in the caller would skip every footprint in the bundle, all 23 of which ship
/// `RunStarts = [0]` or nothing at all.
#[test]
fn an_absent_run_table_is_one_closed_run() {
    let f = footprint(square(), Vec::new(), Vec::new());
    assert_eq!(f.run_count(), 1);
    assert_eq!(f.run(0), (0, 4, true));
}

/// `RunClosed` shorter than `RunStarts` reads as open, not as a panic and not as closed. Closed is
/// the dangerous default: it would fan-fill the interior of a ring the author left open, which is
/// exactly what `FillInterior`'s tooltip says seals an arch.
#[test]
fn a_missing_run_closed_flag_reads_open() {
    let f = footprint(square(), vec![0], Vec::new());
    assert_eq!(f.run(0), (0, 4, false));
}

/// A vertical rock is past `MaxTiltDegrees`, so the footprint does nothing at all — no gap test, no
/// fill. `IsActive` gating the whole band walk is what makes that free rather than a wasted raster.
#[test]
fn tilt_past_the_gate_deactivates_the_footprint() {
    let f = footprint(square(), Vec::new(), Vec::new());
    assert!(f.is_active(Quat::euler(0.0, 0.0, 0.0)));
    assert!(!f.is_active(Quat::euler(90.0, 0.0, 0.0)));
    // 35 is the shipped threshold and the comparison is `<=`, so 30 is in and 40 is out.
    assert!(f.is_active(Quat::euler(30.0, 0.0, 0.0)));
    assert!(!f.is_active(Quat::euler(40.0, 0.0, 0.0)));
}

/// A ring of fewer than two points has no geometry: `HasRing` is false and nothing runs.
#[test]
fn a_degenerate_ring_is_inactive() {
    let f = footprint(vec![v3(0.0, 0.0, 0.0)], Vec::new(), Vec::new());
    assert!(!f.is_active(Quat::euler(0.0, 0.0, 0.0)));
}

/// The fill raises ground below the ring's plane and leaves ground above it alone. The second half
/// is the one worth pinning: `RaiseHeight` is a `max`, so a footprint can never cut terrain, and a
/// `Set` spelling here would carve a hole under every rock on a hill.
#[test]
fn the_fill_raises_and_never_lowers() {
    let terrain = Terrain::new(1000, POSITION_Y);
    let cells = (terrain.height_res * terrain.height_res) as usize;

    let ground = |height01: f32| vec![crate::math::mathx::float2short_mono(height01); cells];
    let f = footprint(square(), Vec::new(), Vec::new());
    let pos = v3(0.0, 0.0, 0.0);
    let rot = Quat::euler(0.0, 0.0, 0.0);
    let scale = v3(1.0, 1.0, 1.0);

    // The ring sits at y=0, which is 0.5 normalised in a box spanning -500..500. Ground at 0.4 is
    // below it and must come up; ground at 0.6 is above it and must not move.
    let mut low = ground(0.4);
    let before = low.clone();
    f.fill(&terrain, &mut low, pos, rot, scale);
    assert!(low.iter().zip(&before).any(|(after, before)| after > before), "nothing was raised");
    assert!(low.iter().zip(&before).all(|(after, before)| after >= before), "a cell was lowered");

    let mut high = ground(0.6);
    let untouched = high.clone();
    f.fill(&terrain, &mut high, pos, rot, scale);
    assert_eq!(high, untouched, "ground above the ring's plane was touched");
}

/// `MaxFill` caps one cell's raise. Without the cap a footprint spanning a deep gutter lifts its
/// floor all the way to the plane; with it the lift stops short, which is the step the tooltip warns
/// about — the behaviour is the game's, and this pins that the clamp is applied at all.
#[test]
fn max_fill_caps_the_raise() {
    let terrain = Terrain::new(1000, POSITION_Y);
    let cells = (terrain.height_res * terrain.height_res) as usize;
    let deep = crate::math::mathx::float2short_mono(0.0);

    let mut capped = footprint(square(), Vec::new(), Vec::new());
    capped.max_fill = 1.0;
    let mut open = footprint(square(), Vec::new(), Vec::new());
    open.max_fill = 400.0;

    let pos = v3(0.0, 0.0, 0.0);
    let rot = Quat::euler(0.0, 0.0, 0.0);
    let scale = v3(1.0, 1.0, 1.0);

    let mut a = vec![deep; cells];
    let mut b = vec![deep; cells];
    capped.fill(&terrain, &mut a, pos, rot, scale);
    open.fill(&terrain, &mut b, pos, rot, scale);

    let peak = |map: &[i16]| *map.iter().max().unwrap();
    assert!(peak(&a) < peak(&b), "MaxFill did not cap the raise");
}

/// `RejectAboveGap <= 0` disables rejection outright, which is every footprint in the bundle today.
/// A nonzero gap against ground the ring cannot reach rejects.
#[test]
fn rejection_is_off_until_a_gap_is_set() {
    let terrain = Terrain::new(1000, POSITION_Y);
    let cells = (terrain.height_res * terrain.height_res) as usize;
    let height = &mut vec![crate::math::mathx::float2short_mono(0.0); cells];
    let map = HeightMap { terrain: &terrain, height };
    let pos = v3(0.0, 0.0, 0.0);
    let rot = Quat::euler(0.0, 0.0, 0.0);
    let scale = v3(1.0, 1.0, 1.0);

    let shipped = footprint(square(), Vec::new(), Vec::new());
    assert!(shipped.check(&map, pos, rot, scale));

    // The ground is 500 m below the ring, so any finite gap limit is exceeded.
    let mut strict = footprint(square(), Vec::new(), Vec::new());
    strict.reject_above_gap = 1.0;
    assert!(!strict.check(&map, pos, rot, scale));
    assert!(strict.measure_gap(&map, pos, rot, scale) > 1.0);
}
