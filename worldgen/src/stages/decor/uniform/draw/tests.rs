use super::*;

/// The walk as `PlaceDecorUniform.Process` spells it: one stream, row by row, column by column.
fn serial(terrain: &Terrain, distance: f32, dither: f32, prefab_count: i32, seed: &mut u32) -> Vec<Site> {
    let (x0, z0) = (terrain.position.x, terrain.position.z);
    let (x1, z1) = (narrow(x0, terrain.extent.x), narrow(z0, terrain.extent.z));
    let mut sites = Vec::new();
    let mut row = z0;
    while row < z1 {
        let mut column = x0;
        while column < x1 {
            let x = narrow(column, seed::range_f32(seed, -dither, dither));
            let z = narrow(row, seed::range_f32(seed, -dither, dither));
            let (norm_x, norm_z) = (normalize_x(terrain, x), normalize_z(terrain, z));
            let roll = seed::value(seed);
            let index = seed::range_i32(seed, 0, prefab_count) as usize;
            sites.push(Site { x, z, norm_x, norm_z, roll, index });
            column = narrow(column, distance);
        }
        row = narrow(row, distance);
    }
    sites
}

fn bits(sites: &[Site]) -> Vec<[u32; 6]> {
    sites
        .iter()
        .map(|s| [s.x.to_bits(), s.z.to_bits(), s.norm_x.to_bits(), s.norm_z.to_bits(), s.roll.to_bits(), s.index as u32])
        .collect()
}

/// Step 0.7 gives 1429 columns, so a batch is 23 rows and the last one is short; step 300 gives
/// four columns, so the whole walk is one inline batch.
#[test]
fn the_batched_draw_is_the_serial_walk() {
    let terrain = Terrain::new(1000, -500.0);
    for (distance, dither, prefab_count, seed0) in
        [(0.7f32, 0.35f32, 7, 1337u32), (1.5, 5.0, 1, 12345), (300.0, 2.0, 3, 0x8000_0001)]
    {
        let mut serial_seed = seed0;
        let expected = serial(&terrain, distance, dither, prefab_count, &mut serial_seed);
        assert!(!expected.is_empty());

        for threads in [1, 0] {
            let (x0, z0) = (terrain.position.x, terrain.position.z);
            let (x1, z1) = (narrow(x0, terrain.extent.x), narrow(z0, terrain.extent.z));
            let mut grid = Grid::new((x0, x1), (z0, z1), distance, dither, prefab_count as usize);
            let (mut seed, mut batch, mut drawn) = (seed0, Vec::new(), Vec::new());
            loop {
                grid.draw_next_batch(&terrain, Par::new(threads), &mut seed, &mut batch);
                if batch.is_empty() {
                    break;
                }
                assert!(batch.len() < BATCH + grid.columns.len(), "a batch stops at the row that reaches BATCH");
                drawn.extend_from_slice(&batch);
            }
            assert_eq!(bits(&drawn), bits(&expected), "distance {distance}, threads {threads}");
            assert_eq!(seed, serial_seed, "the seed left behind, distance {distance}");
        }
    }
}
