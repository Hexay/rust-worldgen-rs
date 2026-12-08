use std::path::Path;

use crate::formats::mapfile::{self, MapData, PrefabData, Vector, WorldData};
use crate::runtime::par::Par;

use super::catalog::{Bounds, Catalog, Entry};
use super::check;
use super::geom;
use super::ops::*;

const SIZE: u32 = 256;
const HRES: usize = 257;
const SRES: usize = 128;
const MONUMENT: u32 = 10;
const ROCK: u32 = 20;
const BUSH: u32 = 30;

fn catalog() -> Catalog {
    let mut c = Catalog::default();
    let bounds = Some(Bounds { center: [0.0; 3], size: [40.0, 10.0, 20.0] });
    c.insert(MONUMENT, Entry { path: "assets/monument/test_site_1.prefab".into(), footprint: bounds });
    c.insert(ROCK, Entry { path: "assets/decor/rock_a.prefab".into(), footprint: None });
    c.insert(BUSH, Entry { path: "assets/decor/bush_a.prefab".into(), footprint: None });
    c
}

fn prefab(id: u32, x: f32, z: f32, yaw: f32) -> PrefabData {
    PrefabData {
        category: "Decor".into(),
        id,
        position: Vector { x, y: 10.0, z },
        rotation: Vector { x: 0.0, y: yaw, z: 0.0 },
        scale: Vector { x: 1.0, y: 1.0, z: 1.0 },
    }
}

fn world() -> WorldData {
    let heights: Vec<u8> = (0..HRES * HRES)
        .flat_map(|i| geom::raw(5.0 + ((i % HRES) as f64 * 0.37).sin() * 8.0 + (i / HRES) as f64 * 0.05).to_le_bytes())
        .collect();
    let mut topology = vec![0i32; SRES * SRES];
    for t in topology.iter_mut().take(SRES * 4) {
        *t = 128 | 4;
    }
    let maps = [
        ("terrain", heights.clone()),
        ("height", heights),
        ("splat", (0..8 * SRES * SRES).map(|i| (i * 7 % 256) as u8).collect()),
        ("biome", (0..5 * SRES * SRES).map(|i| (i * 3 % 256) as u8).collect()),
        ("topology", topology.iter().flat_map(|v| v.to_le_bytes()).collect()),
        ("alpha", vec![255; SRES * SRES]),
        ("water", vec![0; HRES * HRES * 2]),
    ];
    let mut prefabs = vec![prefab(MONUMENT, 0.0, 20.0, 30.0)];
    for i in 0..40 {
        let (x, z) = ((i % 8) as f32 * 25.0 - 100.0, (i / 8) as f32 * 30.0 - 60.0);
        prefabs.push(prefab(if i % 3 == 0 { BUSH } else { ROCK }, x, z, i as f32 * 9.0));
    }
    WorldData {
        size: SIZE,
        maps: maps.into_iter().map(|(name, data)| MapData { name: name.into(), data }).collect(),
        prefabs,
        paths: Vec::new(),
    }
}

fn verdicts_pass(input: &WorldData, output: &WorldData, ops: &PostOps) -> bool {
    let verdicts = check::run(input, Some(output), ops, &catalog());
    for v in &verdicts {
        eprintln!("{} {} {:?} {:?}", if v.pass() { "PASS" } else { "FAIL" }, v.op, v.notes, v.failures);
    }
    verdicts.iter().all(check::Verdict::pass)
}

fn applied(ops: &PostOps) -> WorldData {
    let mut out = world();
    super::apply(&mut out, ops, &catalog()).unwrap();
    out
}

#[test]
fn default_ops_change_nothing() {
    let ops = PostOps::default();
    assert!(ops.is_noop() && super::steps(&ops).is_empty());
    let out = applied(&ops);
    assert_eq!(mapfile::proto::serialize(&out), mapfile::proto::serialize(&world()));
}

#[test]
fn remove_deletes_the_rounded_share_and_the_checker_agrees() {
    let ops = PostOps { seed: 7, remove: vec![Remove { name: "rock".into(), percent: 50 }], ..Default::default() };
    let out = applied(&ops);
    let rocks = |w: &WorldData| w.prefabs.iter().filter(|p| p.id == ROCK).count();
    assert_eq!(rocks(&world()) - rocks(&out), rocks(&world()).div_ceil(2));
    assert_eq!(out.prefabs.iter().filter(|p| p.id == BUSH).count(), 14);
    assert!(verdicts_pass(&world(), &out, &ops));

    let mut tampered = out.clone();
    tampered.prefabs.retain(|p| p.id != BUSH);
    assert!(!check::run(&world(), Some(&tampered), &ops, &catalog()).iter().all(check::Verdict::pass));
}

#[test]
fn thin_clears_the_radius_and_keeps_everything_else() {
    let rule = Thin { around: "test_site".into(), name: "rock".into(), percent: 100, distance: 30.0 };
    let ops = PostOps { thin: vec![rule], ..Default::default() };
    let out = applied(&ops);
    assert!(out.prefabs.len() < world().prefabs.len());
    assert!(out.prefabs.iter().any(|p| p.id == MONUMENT));
    assert!(verdicts_pass(&world(), &out, &ops));
}

#[test]
fn flatten_pulls_the_core_to_the_pad_and_a_tampered_cell_fails() {
    let rule = Flatten { target: "test_site".into(), distance: 40.0, strength: Strength::Max };
    let ops = PostOps { flatten: vec![rule], ..Default::default() };
    let out = applied(&ops);
    assert_ne!(geom::layer(&out, "terrain"), geom::layer(&world(), "terrain"));
    assert!(verdicts_pass(&world(), &out, &ops));

    let mut tampered = out.clone();
    let terrain = geom::layer_mut(&mut tampered, "terrain").unwrap();
    let cell = (HRES / 2 + 20) * HRES + HRES / 2 + 20;
    terrain[cell * 2] ^= 0x40;
    assert!(!check::run(&world(), Some(&tampered), &ops, &catalog()).iter().all(check::Verdict::pass));
}

#[test]
fn partial_strength_closes_its_share_of_the_gap() {
    let rule = Flatten { target: "test_site".into(), distance: 60.0, strength: Strength::Balanced };
    let ops = PostOps { flatten: vec![rule], ..Default::default() };
    assert!(verdicts_pass(&world(), &applied(&ops), &ops));
}

#[test]
fn resample_halves_both_grids_consistently() {
    let ops = PostOps { heightmap: Resolution::Half, splatmap: Resolution::Quarter, ..Default::default() };
    let out = applied(&ops);
    assert_eq!(geom::layer(&out, "height").unwrap().len(), 129 * 129 * 2);
    assert_eq!(geom::layer(&out, "splat").unwrap().len(), 8 * 32 * 32);
    assert_eq!(geom::layer(&out, "topology").unwrap().len(), 32 * 32 * 4);
    assert!(verdicts_pass(&world(), &out, &ops));
}

#[test]
fn custom_prefab_is_replaced_rigidly_around_every_host() {
    let dir = std::env::temp_dir().join(format!("mapx-post-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let donor_path = dir.join("donor.map");
    let mut donor = world();
    donor.prefabs = vec![prefab(MONUMENT, 50.0, -40.0, 90.0), prefab(BUSH, 60.0, -40.0, 15.0),
        prefab(ROCK, 50.0, -20.0, 200.0), prefab(ROCK, 400.0, 400.0, 0.0)];
    let bytes = mapfile::write(&mapfile::Map { version: 10, timestamp_ms: 0, world: donor }, Par::new(1));
    std::fs::write(&donor_path, bytes).unwrap();

    let rule = CustomPrefab { target: "test_site".into(), map: donor_path, margin: 30.0 };
    let ops = PostOps { custom: vec![rule], ..Default::default() };
    let out = applied(&ops);
    assert_eq!(out.prefabs.len(), world().prefabs.len() + 2);
    assert!(verdicts_pass(&world(), &out, &ops));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn parse_rejects_unsupported_settings_by_name() {
    let parse = |text: &str| super::parse::text_relative(text, Path::new("."));
    let ops = parse(r#"{"seed": 3, "heightmapResolution": "Half", "blockedPrefabs": [{"name": "Rock", "percent": 40}],
        "monuments": [{"match": "launch_site", "flattenTerrain": {"enabled": true, "strength": "Strong"},
        "nearbyPrefabRules": [{"name": "rock", "distance": 50}], "customPrefab": {"enabled": false}}]}"#).unwrap();
    assert_eq!((ops.seed, ops.heightmap, ops.remove[0].name.as_str()), (3, Resolution::Half, "rock"));
    assert_eq!((ops.flatten[0].distance, ops.flatten[0].strength), (120.0, Strength::Strong));
    assert_eq!((ops.thin[0].percent, ops.custom.len()), (100, 0));

    for (text, needle) in [
        (r#"{"webhook": {}}"#, "webhook"),
        (r#"{"blockedPrefabs": ["rock"]}"#, "PrefabBlacklist"),
        (r#"{"blockedPrefabs": [{"name": "rock", "children": ["a"]}]}"#, "children"),
        (r#"{"blockedPrefabs": [{"name": "rock", "percent": 0}]}"#, "percent 0"),
        (r#"{"monuments": [{"match": "x", "flattenTerrain": {"scope": "OutsideNoBuildZone"}}]}"#, "OutsideNoBuildZone"),
        (r#"{"monuments": [{"match": "x", "customPrefab": {"enabled": true, "id": "abc"}}]}"#, "customPrefab.id"),
        (r#"{"splatmapResolution": "Double"}"#, "splatmapResolution"),
    ] {
        let error = parse(text).unwrap_err();
        assert!(error.contains(needle), "{text}: {error}");
    }
}

#[test]
fn the_written_record_parses_back_to_the_same_ops() {
    let ops = PostOps {
        seed: 12345,
        remove: vec![Remove { name: "rock".into(), percent: 40 }],
        thin: vec![Thin { around: "launch".into(), name: "bush".into(), percent: 70, distance: 80.5 },
                   Thin { around: "dome".into(), name: "rock".into(), percent: 100, distance: 10.0 }],
        custom: vec![CustomPrefab { target: "compound".into(), map: std::env::temp_dir().join("x.map"), margin: 50.0 }],
        flatten: vec![Flatten { target: "launch".into(), distance: 90.0, strength: Strength::Subtle }],
        heightmap: Resolution::Half,
        splatmap: Resolution::Eighth,
    };
    let text = super::parse::to_value(&ops).to_json();
    let back = super::parse::text_relative(&text, Path::new(".")).unwrap();
    assert_eq!(format!("{back:?}"), format!("{ops:?}"));
}
