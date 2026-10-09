use super::grid_point;
use crate::terrain::sample::Sampler;
use crate::unity::slerp;
use crate::terrain::{Terrain, POSITION_Y};
use crate::unity::v3;

/// 4500/4242's tunnel-entrance monument at x = -1260: the game pushes from cell 131, and pushing
/// from 132 bent Rail 3's search one cell and every rail after it.
#[test]
fn the_cell_is_truncated_from_the_wide_product() {
    let terrain = Terrain::new(4500, POSITION_Y);
    let sampler = Sampler {
        terrain: &terrain,
        height: &[],
        topology: &[],
        biome: &[],
        splat: &[],
        placement: None,
        slerp: slerp::Model::default(),
        wide_normals: true,
        disc: Default::default(),
    };
    let cell = grid_point(&sampler, v3(-1260.0, 12.0, -756.0), 600);
    assert_eq!((cell.x, cell.y), (131, 199));
}
