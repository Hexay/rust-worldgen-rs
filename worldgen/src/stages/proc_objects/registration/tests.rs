use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use super::walk;
use crate::formats::addprefab::Added;
use crate::prefab::assetrules::{AssetPrefab, AssetRules};
use crate::formats::bake::height_maps::{Collider, Library, Mesh, Object, WaterObject};
use crate::terrain::context::Context;
use crate::runtime::inputs::{Debug, Inputs, Switches};
use crate::formats::json::Value;
use crate::unity::matrix::Matrix4x4;
use crate::unity::quat::Quat;
use crate::stages::proc_objects::water;
use crate::stagekit::StageCtx;
use crate::terrain::Terrain;
use crate::unity::{v3, Vec3};

const SIZE: u32 = 1000;
const POND: &str = "test/pond.prefab";
const MOUND: &str = "test/mound.prefab";
const IDENTITY: Quat = Quat { x: 0.0, y: 0.0, z: 0.0, w: 1.0 };

fn object(name: &str, collider: Collider) -> Object {
    let zero = v3(0.0, 0.0, 0.0);
    let one = v3(1.0, 1.0, 1.0);
    Object {
        name: name.to_string(),
        local: Matrix4x4::trs(zero, IDENTITY, one),
        position: zero,
        rotation: IDENTITY,
        scale: one,
        chain: Vec::new(),
        collider,
        order: Some(0),
    }
}

/// POND: an identity-rotation box `AddToWaterMap` with no `WaterBody`, top at y = 10 over x,z ∈ ±10.
/// MOUND: an `AddToHeightMap` quad at y = 50 over x,z ∈ ±15; the unused vertices at y = 60 and 40
/// keep the face off both ray ends — a unit-scale cast misses a hit at exactly `maxDistance`.
fn library() -> Library {
    let pond = WaterObject {
        object: object("pond", Collider::Box { center: v3(0.0, 9.0, 0.0), size: v3(20.0, 2.0, 20.0) }),
        auto_topology: false,
        body: None,
    };
    let quad = |x: f32, z: f32| v3(x, 50.0, z);
    let mound = Mesh {
        center: v3(0.0, 50.0, 0.0),
        extent: v3(15.0, 10.0, 15.0),
        vertices: vec![
            quad(-15.0, -15.0),
            quad(15.0, -15.0),
            quad(-15.0, 15.0),
            quad(15.0, 15.0),
            v3(0.0, 60.0, 0.0),
            v3(0.0, 40.0, 0.0),
        ],
        indices: vec![0, 2, 1, 1, 2, 3],
        hull: None,
    };
    Library::from_parts(
        HashMap::from([(MOUND.to_string(), vec![object("mound", Collider::Mesh(0))])]),
        HashMap::from([(POND.to_string(), vec![pond])]),
        vec![mound],
    )
}

fn rules() -> Arc<AssetRules> {
    let prefab = |id: u32, name: &str| AssetPrefab {
        id,
        name: name.to_string(),
        local_rotation: [0.0, 0.0, 0.0, 1.0],
        local_scale: [1.0, 1.0, 1.0],
        rules: BTreeMap::new(),
        sequences_captured: true,
    };
    Arc::new(AssetRules {
        prefabs: vec![prefab(1, POND), prefab(2, MOUND)],
        folders: Vec::new(),
        capped: false,
        index: Default::default(),
    })
}

fn spawn(id: u32) -> Added {
    let zero: Vec3 = v3(0.0, 0.0, 0.0);
    Added { category: String::new(), id, position: zero, euler: zero, rotation: None, scale: v3(1.0, 1.0, 1.0) }
}

/// Runs the walk over `spawns` on flat ground at y = 0; returns (cells the pond wrote, cells raised).
fn run(spawns: &[Added]) -> (usize, usize) {
    let terrain = Terrain::new(SIZE, crate::terrain::POSITION_Y);
    let cells = (terrain.height_res * terrain.height_res) as usize;
    let ground = crate::math::mathx::float2short_mono(0.5);
    let input = Context {
        terrain: Terrain::new(SIZE, crate::terrain::POSITION_Y),
        height: vec![ground; cells],
        topology: vec![0; (terrain.splat_res * terrain.splat_res) as usize],
        biome: Default::default(),
        splat: Vec::new(),
        placement: None,
        water: Some(vec![0; cells]),
        alpha: None,
    };
    let (inputs, switches, debug) = (Inputs::default(), Switches::default(), Debug::default());
    let profile = crate::runtime::profile::Profile::shared(false);
    let ctx = StageCtx {
        terrain: &terrain,
        seed: 0,
        world_seed: 0,
        order: 0,
        class: "ProcessProceduralObjects",
        input: &input,
        fields: &Value::Null,
        input_dir: Path::new(""),
        trace: Path::new(""),
        par: crate::runtime::par::Par::new(1),
        profile: &profile,
        claims: false,
        dll: "",
        inputs: &inputs,
        switches: &switches,
        debug: &debug,
        paths: &[],
        spawns,
        procgen: &[],
        procedural: &[],
        handoff: &crate::stagekit::Handoff::default(),
    };
    let mut height = input.height.clone();
    let mut water = water::Run::new(&ctx).expect("the boundary carries a water layer");
    walk(&ctx, &library(), Some(&*rules()), &mut height, Some(&mut water));
    let wrote = water.water.iter().filter(|&&w| w != 0).count();
    let raised = height.iter().filter(|&&h| h != ground).count();
    (wrote, raised)
}

/// A height object registered *after* a water one must not hide the ground it raises from that
/// water's `GetHeight01` test. Run height-first, the mound lifts the ground to 50 m under the
/// pond's 10 m surface and every pond cell is rejected.
#[test]
fn water_registered_before_a_height_object_does_not_see_its_ground() {
    let (wrote, raised) = run(&[spawn(1), spawn(2)]);
    assert!(raised > 0, "the mound raised nothing, so the order below is untested");
    assert!(wrote > 0, "the pond, registered first, wrote no water: height ran ahead of it");

    // Control: registered after the mound, the pond does see the raised ground and writes nothing.
    let (wrote_after, raised_after) = run(&[spawn(2), spawn(1)]);
    assert_eq!(raised_after, raised);
    assert_eq!(wrote_after, 0, "the pond wrote under a mound 40 m above its surface");
}
