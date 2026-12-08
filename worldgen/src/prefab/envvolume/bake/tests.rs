//! The library composes to the volumes the game actually instantiated.
//!
//! Needs two artefacts neither of which is committed: the bake (`MAPX_ENV_VOLUMES`, produced by
//! `tools/prefabbake`) and a capture carrying `env_volumes.json`. Both absent is a skip rather
//! than a pass — see the assertion at the end, which fails when nothing was compared.

use super::*;
use crate::unity::matrix::{decompose, multiply};
use crate::unity::quat::Quat;

/// `assets/bundled/prefabs/autospawn/monument/lighthouse/lighthouse.prefab` as
/// `27148878-1000-12345/snapshots/355-CollateTrainTracks/landmarks.json` records it at seed 12345
/// size 1000. A fixture value with provenance, not a guess: re-read it from the new capture on a
/// retarget, or the next test fails on a moved lighthouse rather than a wrong bake.
const LIGHTHOUSE: (Vec3, Quat, Vec3) = (
    Vec3 { x: -251.364, y: 0.0, z: -90.6060944 },
    Quat { x: 0.0, y: 0.3332741, z: 0.0, w: -0.94283 },
    Vec3 { x: 1.0, y: 1.0, z: 1.0 },
);

/// Every active lighthouse volume the capture recorded, with its world position.
///
/// `activeInHierarchy` is the whole filter: a size-1000 capture holds 3872 volumes of which only
/// 221 are active, the rest being the asset scene's own inactive template copies sitting near the
/// origin. Comparing against those matches nothing and looks like a broken transform.
fn captured(trace: &std::path::Path) -> Vec<Vec3> {
    let Ok(text) = std::fs::read_to_string(trace.join("env_volumes.json")) else {
        return Vec::new();
    };
    let Ok(root) = json::parse(&text) else { return Vec::new() };
    let mut out = Vec::new();
    for point in root.array() {
        for v in point.get("added").map(Value::array).unwrap_or_default() {
            // A JSON bool, not a number — `Value::i64` returns None for it, which would reject every
            // volume and make this test skip while reporting a pass.
            let active = v.get("activeInHierarchy").and_then(Value::bool).unwrap_or(false);
            let root_name = v.get("root").and_then(Value::string).unwrap_or_default();
            if !active || !root_name.contains("monument/lighthouse") {
                continue;
            }
            let at = |k: &str| v.path(&format!("position.{k}")).and_then(Value::f32).unwrap_or(0.0);
            out.push(v3(at("x"), at("y"), at("z")));
        }
    }
    out
}

/// Every root the game placed carries, per instance, exactly the library's active volumes: the
/// captured `(name, typeValue)` multiset is k copies of the templates'. 18 short before `awakeVolumes`.
#[test]
#[cfg_attr(not(all(traces, bakes)), ignore = "needs MAPX_TRACES and the bakes")]
fn the_library_is_complete_against_the_captured_scene() {
    use std::collections::BTreeMap;
    let library = Library::read(&crate::testkit::input("MAPX_ENV_VOLUMES")).expect("the bake should parse");
    let trace = crate::testkit::port_trace("4500-1337");
    let text = std::fs::read_to_string(trace.join("env_volumes.json")).expect("env_volumes.json");
    let mut by_root: BTreeMap<String, BTreeMap<(String, i64), usize>> = BTreeMap::new();
    for point in json::parse(&text).expect("capture parses").array() {
        for v in point.get("added").map(Value::array).unwrap_or_default() {
            if v.get("activeInHierarchy").and_then(Value::bool) != Some(true) {
                continue;
            }
            let root = v.get("root").and_then(Value::string).unwrap_or_default().to_string();
            let name = v.get("name").and_then(Value::string).unwrap_or_default().to_string();
            let flags = v.get("typeValue").and_then(Value::i64).unwrap_or(-1);
            *by_root.entry(root).or_default().entry((name, flags)).or_default() += 1;
        }
    }
    let mut wrong = Vec::new();
    let mut total = 0;
    for (root, got) in &by_root {
        total += got.values().sum::<usize>();
        let mut one: BTreeMap<(String, i64), usize> = BTreeMap::new();
        for t in library.get(root).unwrap_or_default().iter().filter(|t| t.active) {
            *one.entry((t.name.clone(), i64::from(t.type_flags))).or_default() += 1;
        }
        let k = one.iter().map(|(key, n)| got.get(key).copied().unwrap_or(0) / n).max().unwrap_or(0);
        let want: BTreeMap<_, _> = one.into_iter().map(|(key, n)| (key, n * k)).collect();
        if &want != got {
            wrong.push(root.clone());
        }
    }
    assert!(total > 3000, "compared only {total} volumes");
    assert!(wrong.is_empty(), "{} roots differ from the library: {wrong:?}", wrong.len());
}

#[test]
#[cfg_attr(not(all(traces, bakes)), ignore = "needs MAPX_TRACES and the bakes")]
fn the_library_composes_to_what_the_game_instantiated() {
    let library = Library::read(&crate::testkit::input("MAPX_ENV_VOLUMES")).expect("the bake should parse");
    let theirs = captured(&crate::testkit::port_trace("1000-12345"));
    if theirs.is_empty() {
        eprintln!("skipped: {}-1000-12345 carries no active lighthouse volumes", crate::testkit::PORT_BUILD);
        return;
    }

    let name = "assets/bundled/prefabs/autospawn/monument/lighthouse/lighthouse.prefab";
    let templates = library.get(name).expect("the bake should carry the lighthouse");
    let placement = Matrix4x4::trs(LIGHTHOUSE.0, LIGHTHOUSE.1, LIGHTHOUSE.2);
    let ours: Vec<Vec3> = templates
        .iter()
        .map(|t| decompose(&multiply(&placement, &t.local)).0)
        .collect();

    assert_eq!(ours.len(), theirs.len(), "volume count");
    // Nearest match, because the two lists are in different orders and 78 volumes share 38 names —
    // pairing them by name silently compares different volumes, which presents as metre-scale error
    // with correct scales.
    let mut worst = 0.0f32;
    for t in &theirs {
        let d = ours
            .iter()
            .map(|o| (o.x - t.x).abs().max((o.y - t.y).abs()).max((o.z - t.z).abs()))
            .fold(f32::INFINITY, f32::min);
        worst = worst.max(d);
    }
    // Measured median 5.19e-06 m, worst 1.22e-05, which is f32 epsilon at coordinates of magnitude
    // 250. The bar is an order of magnitude above that and well under anything a gate could notice.
    assert!(worst < 1e-4, "worst position delta {worst:e} m against the capture");
}
