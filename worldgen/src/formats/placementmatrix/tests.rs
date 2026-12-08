use super::*;

/// The order-11 record verbatim, trimmed to the fields this module reads. Bits are the capture's,
/// and the decimals are deliberately the ones `landmarks.json` carries — one to two ulps out — so a
/// reader that falls back to them fails here instead of quietly costing a ulp of uv.
const RECORD: &str = r#"{
  "capped": false,
  "records": [
    { "order": 11, "index": 0, "count": 1,
      "fullName": "assets/bundled/prefabs/autospawn/mountain/mountain_1.prefab",
      "pos":   { "x": 1082.803, "y": 23.41659, "z": -1122.26587,
                 "bits": [1149721010, 1102796077, 3297527938] },
      "rot":   { "x": 0.0, "y": 0.9924442, "z": 0.0, "w": 0.122696944,
                 "bits": [0, 1065226450, 0, 1039878280] },
      "scale": { "x": 1.00000024, "y": 1.0, "z": 1.00000024,
                 "bits": [1065353216, 1065353216, 1065353216] } },
    { "order": 13, "index": 0, "fullName": "elsewhere.prefab",
      "pos":   { "bits": [0, 0, 0] },
      "rot":   { "bits": [0, 0, 0, 1065353216] },
      "scale": { "bits": [1065353216, 1065353216, 1065353216] } }
  ]
}"#;

fn write(text: &str, name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn reads_the_bits_and_not_the_decimals() {
    let path = write(RECORD, "mapx-placementmatrix-bits.json");
    let spawns = read(&path, 11).unwrap().unwrap();
    assert_eq!(spawns.len(), 1, "order 13 must not leak in");

    let spawn = &spawns[0];
    assert_eq!(spawn.rotation.y.to_bits(), 1065226450);
    assert_eq!(spawn.rotation.w.to_bits(), 1039878280);
    // The decimal spelling of the scale parses to 1065353218; the bits say exactly 1.0.
    assert_eq!(spawn.scale.x, 1.0);
    assert_eq!(spawn.scale.z, 1.0);
    assert_eq!(spawn.position.x.to_bits(), 1149721010);
}

/// A trace taken before the probe change must fall back rather than fail — every monument capture
/// on disk predates it.
#[test]
fn a_missing_file_is_not_an_error() {
    let path = std::env::temp_dir().join("mapx-placementmatrix-absent.json");
    let _ = std::fs::remove_file(&path);
    assert!(read(&path, 11).unwrap().is_none());
}

/// A capped dump would leave some monuments on the imprecise transform with nothing to show for it.
#[test]
fn a_capped_dump_is_refused() {
    let path = write(&RECORD.replace("\"capped\": false", "\"capped\": true"), "mapx-pm-capped.json");
    assert!(read(&path, 11).unwrap_err().contains("capped"));
}

/// The probe wrote decimals before it wrote bits; reading the decimals is the bug this module
/// exists to prevent, so a bit-less record is an error rather than a silent downgrade.
#[test]
fn a_record_without_bits_is_refused() {
    let text = r#"{"records":[{"order":11,"index":0,"fullName":"a.prefab",
        "pos":{"x":1.0,"y":2.0,"z":3.0},"rot":{"bits":[0,0,0,1065353216]},
        "scale":{"bits":[1065353216,1065353216,1065353216]}}]}"#;
    let path = write(text, "mapx-pm-nobits.json");
    assert!(read(&path, 11).unwrap_err().contains("raw-bit"));
}

#[test]
fn repeated_prefabs_keep_capture_order() {
    let text = r#"{"records":[
        {"order":5,"index":0,"fullName":"a.prefab","pos":{"bits":[1065353216,0,0]},
         "rot":{"bits":[0,0,0,1065353216]},"scale":{"bits":[1065353216,1065353216,1065353216]}},
        {"order":5,"index":0,"fullName":"a.prefab","pos":{"bits":[1073741824,0,0]},
         "rot":{"bits":[0,0,0,1065353216]},"scale":{"bits":[1065353216,1065353216,1065353216]}}]}"#;
    let path = write(text, "mapx-pm-repeat.json");
    let map = by_prefab(read(&path, 5).unwrap().unwrap());
    let queue = &map["a.prefab"];
    assert_eq!([queue[0].position.x, queue[1].position.x], [1.0, 2.0]);
}

/// Untagged records are the pre-modifier-hook vintage and are placements. `RECORD` carries no
/// `source`, and every monument capture on disk is of that vintage.
#[test]
fn an_untagged_record_is_a_placement() {
    let path = write(RECORD, "mapx-pm-untagged.json");
    assert_eq!(read(&path, 11).unwrap().unwrap()[0].source, Source::Placement);
}

/// A tag nobody wrote is a probe change this reader has not been taught, and guessing which bucket
/// it belongs in is how a record ends up silently misfiled.
#[test]
fn an_unknown_source_is_refused() {
    let text = RECORD.replace(r#""index": 0, "count": 1,"#, r#""index": 0, "source": "volume","#);
    let path = write(&text, "mapx-pm-badsource.json");
    assert!(read(&path, 11).unwrap_err().contains("volume"));
}

/// The point of the modifier hook: a prefab with no `TerrainPlacement` still gets a spawn transform.
#[test]
fn a_modifier_only_monument_is_read() {
    let text = r#"{"records":[
        {"order":7,"index":0,"source":"modifier","fullName":"lighthouse.prefab",
         "pos":{"bits":[1073741824,0,0]},"rot":{"bits":[0,0,0,1065353216]},
         "scale":{"bits":[1065353216,1065353216,1065353216]}}]}"#;
    let path = write(text, "mapx-pm-modifier.json");
    let map = by_prefab(read(&path, 7).unwrap().unwrap());
    assert_eq!(map["lighthouse.prefab"][0].position.x, 2.0);
}

/// A monument carrying both kinds emits a record from each postfix with the same three arguments.
/// Two entries in the queue would hand the NEXT monument of this prefab this one's position, which
/// is the same fault the per-placement filter above prevents. The placement record wins, and the
/// transform is identical either way — asserted here so the preference stays about the matrices.
#[test]
fn a_monument_with_both_kinds_yields_one_spawn() {
    let record = |source: &str, x: u32| {
        format!(
            r#"{{"order":9,"index":0,"source":"{source}","fullName":"a.prefab",
              "pos":{{"bits":[{x},0,0]}},"rot":{{"bits":[0,0,0,1065353216]}},
              "scale":{{"bits":[1065353216,1065353216,1065353216]}}}}"#
        )
    };
    // Modifier first, so the collapse cannot be passing by keeping whichever it saw first.
    let text = format!(
        r#"{{"records":[{},{},{}]}}"#,
        record("modifier", 1065353216),
        record("placement", 1065353216),
        record("modifier", 1073741824)
    );
    let path = write(&text, "mapx-pm-both.json");
    let map = by_prefab(read(&path, 9).unwrap().unwrap());
    let queue = &map["a.prefab"];
    assert_eq!(queue.len(), 2, "one entry per monument, not per postfix");
    assert_eq!(queue[0].source, Source::Placement);
    assert_eq!(queue[0].position.x, 1.0);
    // The second monument keeps its own position rather than inheriting the first's.
    assert_eq!(queue[1].position.x, 2.0);
}

/// A prefab with two `TerrainPlacement`s emits two records carrying one monument's transform. Take
/// both and the *next* monument of that prefab silently inherits this one's position.
#[test]
fn only_the_first_placement_of_each_monument_is_kept() {
    let at = |x: u32, i: u32| {
        format!(
            r#"{{"order":5,"index":{i},"count":2,"fullName":"a.prefab","pos":{{"bits":[{x},0,0]}},
              "rot":{{"bits":[0,0,0,1065353216]}},
              "scale":{{"bits":[1065353216,1065353216,1065353216]}}}}"#
        )
    };
    // Two monuments, two placements each, interleaved as the game applies them.
    let text = format!(
        r#"{{"records":[{},{},{},{}]}}"#,
        at(1065353216, 0),
        at(1065353216, 1),
        at(1073741824, 0),
        at(1073741824, 1)
    );
    let path = write(&text, "mapx-pm-two-placements.json");
    let spawns = read(&path, 5).unwrap().unwrap();
    assert_eq!(spawns.len(), 2, "one entry per monument, not per placement");
    assert_eq!([spawns[0].position.x, spawns[1].position.x], [1.0, 2.0]);
}

/// Whether this file is *derivable*, which decides whether a trace-free run has to do without it.
///
/// `World.AddPrefab` hands `Serialization.AddPrefab` the caller's rotation and then re-derives the
/// one `SpawnPrefab` gets as `Quaternion.Euler(rotation.eulerAngles)`. `PrefabData` stores that same
/// `eulerAngles`, so `prefabs.json` and this file are two recordings of one quaternion and
/// `Quat::euler` of the former must reproduce the latter to the bit. If it does, a worker with no
/// capture can compute what `landmarks.json` only approximates — the 1-2 ulps the module header
/// measures — and the file is a convenience rather than an input.
///
/// The match count is asserted so an empty join cannot read as a pass.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn the_spawn_transform_is_derivable_from_the_prefab_record() {
    let dir = crate::testkit::port_trace("4500-1337");
    let records = crate::pipeline::schedule::stage_records(&dir).unwrap_or_else(|why| panic!("{why}"));
    let mut spawns = Vec::new();
    for record in records.iter().filter(|r| r.class == "PlaceMonuments") {
        match read(&locate(&dir), i64::from(record.order)) {
            Ok(Some(found)) => spawns.extend(found),
            other => panic!("no PlaceMonuments@{} matrices in {}: {other:?}", record.order, dir.display()),
        }
    }
    let added = crate::formats::addprefab::read(&dir).unwrap_or_else(|why| panic!("{why}"));

    // Position is exact in every recording, so it is the join key rather than a thing under test.
    let by_position: HashMap<[u32; 3], &crate::formats::addprefab::Added> = added
        .iter()
        .map(|a| ([a.position.x.to_bits(), a.position.y.to_bits(), a.position.z.to_bits()], a))
        .collect();

    let (mut matched, mut wrong) = (0, Vec::new());
    for spawn in &spawns {
        let key =
            [spawn.position.x.to_bits(), spawn.position.y.to_bits(), spawn.position.z.to_bits()];
        let Some(a) = by_position.get(&key) else { continue };
        matched += 1;
        let rebuilt = crate::unity::quat::Quat::euler(a.euler.x, a.euler.y, a.euler.z);
        let got = [rebuilt.x.to_bits(), rebuilt.y.to_bits(), rebuilt.z.to_bits(), rebuilt.w.to_bits()];
        let want = [
            spawn.rotation.x.to_bits(),
            spawn.rotation.y.to_bits(),
            spawn.rotation.z.to_bits(),
            spawn.rotation.w.to_bits(),
        ];
        let scale_got = [a.scale.x.to_bits(), a.scale.y.to_bits(), a.scale.z.to_bits()];
        let scale_want = [spawn.scale.x.to_bits(), spawn.scale.y.to_bits(), spawn.scale.z.to_bits()];
        if got != want || scale_got != scale_want {
            wrong.push(format!(
                "{}: rot {got:?} want {want:?}, scale {scale_got:?} want {scale_want:?}",
                spawn.full_name
            ));
        }
    }

    eprintln!("derived {matched} of {} PlaceMonuments spawn transforms", spawns.len());
    assert!(matched >= 10, "only {matched} of {} spawns joined a prefab record", spawns.len());
    assert!(wrong.is_empty(), "{} of {matched} not derivable:\n{}", wrong.len(), wrong.join("\n"));
}
