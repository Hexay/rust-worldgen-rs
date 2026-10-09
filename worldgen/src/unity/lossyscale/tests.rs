use super::*;
use crate::oracle::procobj_reader::{read_objects, read_transforms};

mod root_rotation;
mod spawn_rotation;
mod world_rotation;

/// Against `Transform.lossyScale` as the game read it, for every captured object: this formula over
/// the captured local chain must reproduce it to the bit, and column magnitudes of the captured
/// world matrix are the control it has to beat.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn lossy_scale_matches_every_captured_getter() {
    let meshes = std::fs::read(crate::testkit::trace("25675327-1000-12345-procobj/procobj-meshes.bin")).unwrap();
    let transforms =
        std::fs::read(crate::testkit::trace("25675327-1000-12345-procobj/procobj-transforms.bin")).unwrap();
    let objects = read_objects(&meshes).unwrap();
    let transforms = read_transforms(&transforms).unwrap();
    let (mut exact, mut control, mut checked) = (0, 0, 0);
    for t in &transforms {
        let Some(object) = objects.iter().find(|o| o.index == t.index) else { continue };
        let ours = lossy_scale(t.chain.iter().rev().map(|l| (l.local_rotation, l.local_scale)));
        let m = &object.local_to_world;
        let col = |c: usize| (m[0][c] * m[0][c] + m[1][c] * m[1][c] + m[2][c] * m[2][c]).sqrt();
        let magnitudes = v3(col(0), col(1), col(2));
        exact += (ours == object.scale) as usize;
        control += (magnitudes == object.scale) as usize;
        checked += 1;
        if ours != object.scale {
            println!("obj {} getter {:?} unity {:?} magnitudes {:?}", t.index, object.scale, ours, magnitudes);
        }
    }
    println!("lossyScale: unity formula {exact}/{checked}, column magnitudes {control}/{checked}");
    assert!(checked >= 20, "only {checked} objects paired");
    assert_eq!(exact, checked);
}
