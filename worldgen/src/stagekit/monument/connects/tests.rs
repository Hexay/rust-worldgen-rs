use super::*;

fn bits(v: Vec3) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

/// At 6000 (res 800) a 75 m extent is 0.0125 normalised, and `* 800` is 10.00000015 wide but 10 at
/// CeilToInt's float parameter. The wide spelling bent 6000/1337's Trail Layout (Road 79) two cells.
#[test]
fn the_push_radius_ceils_the_narrowed_product() {
    let terrain = crate::terrain::Terrain::new(6000, crate::terrain::POSITION_Y);
    let monument = |extent: f32| Monument {
        kind: String::new(),
        position: Vec3::default(),
        extents: crate::unity::v3(extent, 10.0, extent),
        connects: Vec::new(),
    };
    assert_eq!(path_finder_radius(&monument(75.0), &terrain, 800), 10);
    assert_eq!(path_finder_radius(&monument(37.5), &terrain, 800), 5);
    assert_eq!(path_finder_radius(&monument(50.0), &terrain, 800), 7);
}

/// Every root monument's connectors, composed the way `from_spawns` composes them, against the
/// `$worldPosition`/`$worldForward` the game recorded — roads, rails, trails, power and boats at
/// 4500/1337 in one pass, so a connector residual is named here rather than found one path at a
/// time. Rotations are checked too, against the recorded `Transform.rotation` of every monument.
/// The stored rotation is not the spawn argument (`NormalizeSafe` moves it an ulp), and the forward
/// is the composed world rotation applied to +z, not the root applied to a flattened forward; both
/// wrong spellings are run as controls and must each miss some recorded connector.
///
/// Tunnel connectors are left out: they are nested, and so is `fishing_village_b`'s Power, whose
/// `$localPosition` hangs off an intermediate parent no dump records — see `place`.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn every_derived_connector_matches_the_recorded_one() {
    let dir = crate::testkit::trace("25675327-4500-1337");
    let added = crate::formats::addprefab::read(&dir).unwrap_or_else(|why| panic!("{why}"));
    let entries = std::fs::read_dir(dir.join("snapshots")).expect("the capture carries snapshots");
    // The latest boundary that recorded monuments, so every root monument is in it.
    let mut boundaries: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path().join("landmarks.json")))
        .filter(|p| p.is_file())
        .collect();
    boundaries.sort();
    let text = std::fs::read_to_string(boundaries.last().expect("no landmarks.json")).unwrap();
    let root = json::parse(&text).unwrap();

    let mut recorded = Vec::new();
    for m in root.get("monuments").map(Value::array).unwrap_or_default() {
        let (Some(name), Some(p), Some(r), Some(connects)) = (
            m.get("name").and_then(Value::string),
            m.get("position").and_then(Value::vec3),
            m.get("rotation").map(Value::array),
            m.get("pathConnects"),
        ) else {
            continue;
        };
        let at = [p[0].to_bits(), p[1].to_bits(), p[2].to_bits()];
        let Some(spawn) = added.iter().find(|a| bits(a.position) == at) else { continue };
        let c = |i: usize| r.get(i).and_then(Value::f32).unwrap_or(0.0).to_bits();
        recorded.push((name.to_string(), spawn, [c(0), c(1), c(2), c(3)], world_connects(connects)));
    }
    let mut wanted: Vec<String> = recorded.iter().map(|(n, ..)| n.clone()).collect();
    wanted.sort();
    wanted.dedup();
    let library = prefab_connects(&dir, &wanted).unwrap();

    let (mut exact, mut missed) = (0, Vec::new());
    // Controls: connectors the spawn argument (not the stored rotation) or a flattened forward
    // (not the composed world rotation) would have got wrong. Zero means the capture cannot tell
    // the right composition from the wrong one.
    let (mut raw_wrong, mut flat_wrong) = (0, 0);
    for (name, spawn, rotation, theirs) in &recorded {
        let s = stored_rotation(spawn);
        assert_eq!([s.x, s.y, s.z, s.w].map(f32::to_bits), *rotation, "{name}: stored rotation");
        let prefab = library.get(name).cloned().unwrap_or_default();
        let raw = quat::Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z);
        let by_raw = place(prefab.clone(), spawn.position, raw, spawn.scale);
        let flattened: Vec<Option<Vec3>> = prefab
            .iter()
            .map(|c| c.local_rotation.map(|l| s.rotate_native(l.rotate_native(v3(0.0, 0.0, 1.0)))))
            .collect();
        let ours = place(prefab, spawn.position, s, spawn.scale);
        assert_eq!(ours.len(), theirs.len(), "{name}: connector count");
        for (i, (o, t)) in ours.iter().zip(theirs).enumerate() {
            if t.kind == "Tunnel" {
                continue;
            }
            raw_wrong += (bits(by_raw[i].position) != bits(t.position)) as usize;
            flat_wrong += flattened[i].is_some_and(|f| bits(f) != bits(t.forward)) as usize;
            if bits(o.position) == bits(t.position) && bits(o.forward) == bits(t.forward) {
                exact += 1;
            } else {
                missed.push(format!(
                    "{} #{i} {}: position {:?} want {:?}  forward {:?} want {:?}",
                    name.rsplit('/').next().unwrap_or(name),
                    t.kind,
                    bits(o.position),
                    bits(t.position),
                    bits(o.forward),
                    bits(t.forward)
                ));
            }
        }
    }
    eprintln!(
        "{exact} connectors exact over {} monuments; raw rotation would miss {raw_wrong}, flattened forward {flat_wrong}; missed:",
        recorded.len()
    );
    for line in &missed {
        eprintln!("  {line}");
    }
    assert!(exact > 200, "only {exact} connectors compared — the join is not finding the monuments");
    assert!(missed.is_empty(), "every non-Tunnel connector must be bit-exact");
    assert!(raw_wrong > 0, "no connector tells the stored rotation from the spawn argument");
    assert!(flat_wrong > 0, "no connector tells the composed forward from the flattened one");
}
