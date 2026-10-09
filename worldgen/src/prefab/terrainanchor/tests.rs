use super::*;
use crate::terrain::sample::SHORT_2_FLOAT;
use crate::terrain::{Terrain, POSITION_Y};

/// `maximize_height_from` against `apply_mode` over hilly terrain, with the hint carried across
/// calls the way the cliff placer carries it — the verdict and `pos.y` must agree bit for bit.
#[test]
fn a_hinted_walk_agrees_with_the_library_order_walk() {
    let terrain = Terrain::new(1000, POSITION_Y);
    let mut state = 0x9e37_79b9u32;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as f32 / u32::MAX as f32
    };
    // Smooth hills, a few metres high, so some poses fit and some do not.
    let res = terrain.height_res as usize;
    let height: Vec<i16> = (0..terrain.height_len())
        .map(|i| {
            let (x, z) = ((i % res) as f32, (i / res) as f32);
            ((0.5 + 0.004 * (x * 0.02).sin() * (z * 0.027).cos()) / SHORT_2_FLOAT) as i16
        })
        .collect();
    let topology = vec![0i32; terrain.splat_len()];
    let biome = vec![0u8; terrain.splat_len() * crate::terrain::BIOME_CHANNELS];
    let splat = vec![0u8; terrain.splat_len() * crate::terrain::SPLAT_CHANNELS];
    let sampler = Sampler {
        terrain: &terrain,
        height: &height,
        topology: &topology,
        biome: &biome,
        splat: &splat,
        placement: None,
        slerp: crate::unity::slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    };

    let anchors: Vec<TerrainAnchor> = (0..30)
        .map(|_| TerrainAnchor {
            extents: 1.0 + 3.0 * next(),
            offset: next() - 0.5,
            radius: 3.0 * next(),
            slope_scale: next(),
            world_position: v3(40.0 * next() - 20.0, next(), 40.0 * next() - 20.0),
        })
        .collect();

    let (mut hint, mut placed, mut rejected) = ([0usize; 2], 0, 0);
    for _ in 0..4000 {
        let pos = v3(100.0 + 800.0 * next() - 500.0, 0.0, 100.0 + 800.0 * next() - 500.0);
        let rot = Quat::euler(6.0 * next() - 3.0, 360.0 * next(), 6.0 * next() - 3.0);
        let scale = v3(1.0, 0.8 + 0.4 * next(), 1.0);
        let (mut want, mut got) = (pos, pos);
        let ok = apply_mode(&anchors, &sampler, None, AnchorMode::MaximizeHeight, &mut want, rot, scale);
        assert_eq!(maximize_height_from(&anchors, &sampler, &mut got, rot, scale, &mut hint), ok);
        assert_eq!(want.y.to_bits(), got.y.to_bits());
        if ok { placed += 1 } else { rejected += 1 }
    }
    assert!(placed > 0 && rejected > 0, "both branches exercised: {placed} placed, {rejected} rejected");
}
