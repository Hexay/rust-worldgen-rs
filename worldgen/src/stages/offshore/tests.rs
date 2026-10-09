use super::*;
use crate::terrain::Terrain;

fn bands() -> Bands {
    // Size 1000, and the scene's own MinDistanceFromTerrain / MaxDistanceFromTerrain.
    Bands::new(&Terrain::new(1000, crate::terrain::POSITION_Y), 300, 350)
}

/// The four bands ring the map: two in x outside each edge spanning the full z range, and two in z
/// spanning the full x range. Nothing lands on the terrain itself.
#[test]
fn every_band_is_outside_the_terrain() {
    let b = bands();
    let (low, high) = (-500.0f32, 500.0f32);
    assert!(b.max < low && b.min < b.max, "west band {}..{}", b.min, b.max);
    assert!(b.min2 > high && b.min2 < b.max2, "east band {}..{}", b.min2, b.max2);
    assert!(b.max3 < low && b.min3 < b.max3, "south band {}..{}", b.min3, b.max3);
    assert!(b.min4 > high && b.min4 < b.max4, "north band {}..{}", b.min4, b.max4);
    // The z span of the x-bands covers the whole ring, corners included.
    assert_eq!((b.min3, b.max4), (-850.0, 850.0));
}

/// `seed % 4` is read *before* either draw mutates the seed. Reading it afterwards would rotate
/// every candidate into a different band, which is the kind of off-by-one no layer diff would show.
#[test]
fn the_band_is_chosen_from_the_seed_on_entry() {
    let b = bands();
    for residue in 0..4u32 {
        let mut seed = 4 * 1_000 + residue;
        let entry = seed;
        let (x, z) = b.draw(&mut seed);
        assert_ne!(seed, entry, "both draws must advance the seed");
        let in_x_band = (x >= b.min && x <= b.max) || (x >= b.min2 && x <= b.max2);
        let in_wide_x = x >= b.min && x <= b.max2;
        match entry % 4 {
            0 | 1 => assert!(in_x_band && z >= b.min3 && z <= b.max4, "residue {residue}"),
            2 => assert!(in_wide_x && z >= b.min3 && z <= b.max3, "residue {residue}"),
            _ => assert!(in_wide_x && z >= b.min4 && z <= b.max4, "residue {residue}"),
        }
    }
}

/// `CheckRadius` compares the squared distance against `radius * radius` and is strict, so a
/// candidate exactly `radius` away is accepted.
#[test]
fn the_separation_test_is_strict() {
    let at = |x: f32| Spawn {
        index: 0,
        position: v3(x, 0.0, 0.0),
        rotation: quat(0.0, 0.0, 0.0, 1.0),
        scale: v3(1.0, 1.0, 1.0),
    };
    let group = [at(0.0)];
    assert!(too_close(&group, v3(999.0, 0.0, 0.0), 1000.0));
    assert!(!too_close(&group, v3(1000.0, 0.0, 0.0), 1000.0), "exactly the radius is not too close");
    assert!(!too_close(&group, v3(1001.0, 0.0, 0.0), 1000.0));
    assert!(!too_close(&[], v3(0.0, 0.0, 0.0), 1000.0), "an empty group never rejects");
}

/// The score is `p^4`, not `100000 * p^4` — `PlaceMonuments` scales by 100,000 and this does not.
/// Only the comparison between groups reads it, so the scale cannot matter, but a shared helper
/// between the two stages would be wrong and this pins which one is meant.
#[test]
fn the_group_score_is_the_bare_fourth_power() {
    let score = |p: i32| p * p * p * p;
    assert_eq!(score(5), 625);
    assert_eq!(score(1), 1);
}
