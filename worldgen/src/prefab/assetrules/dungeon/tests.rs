use super::*;

/// A `module_900x900_2way_moonpool` record, trimmed to what this module reads. The bits are the
/// capture's: 1083179008 is 4.5, 1060439284 is 0.7071068. The decimals are deliberately left in and
/// deliberately not read.
const RECORD: &str = r#"{
  "dungeonWalk": true,
  "prefabs": [
    { "name": "underwater-lab-base/module_900x900_2way_moonpool.prefab",
      "dungeonComponents": {
        "gridCells": [], "gridLinks": [], "baseTransitions": [],
        "baseLinks": [
          { "type": "Room", "cost": 1, "maxFloor": 1,
            "maxCountLocal": -1, "maxCountGlobal": -1, "maxCountIdentifier": -1,
            "sockets": [
              { "name": "socket_hatch",
                "localPosition": { "x": 4.5, "y": 0.0, "z": 0.0, "bits": [1083179008, 0, 0] },
                "localRotation": { "x": 0.0, "y": 0.7071068, "z": 0.0, "w": 0.7071068,
                                   "bits": [0, 1060439284, 0, 1060439284] },
                "localScale": { "bits": [1065353216, 1065353216, 1065353216] },
                "type": "Horizontal", "male": true, "female": true }
            ],
            "volumes": [
              { "name": "volume",
                "localPosition": { "bits": [0, 0, 0] },
                "localRotation": { "bits": [0, 0, 0, 1065353216] },
                "localScale": { "bits": [1065353216, 1065353216, 1065353216] },
                "center": { "bits": [0, 0, 0] },
                "size": { "bits": [1065353216, 1065353216, 1065353216] } }
            ] }
        ] } },
    { "name": "decor/rock.prefab" }
  ]
}"#;

fn write(text: &str, name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn reads_a_base_link_from_bits() {
    let path = write(RECORD, "mapx-dungeon-baselink.json");
    let (walked, prefabs) = read(&path).unwrap();
    assert!(walked);
    assert_eq!(prefabs.len(), 1, "a prefab with no components must not appear");

    let link = &prefabs[0].1.base_links[0];
    assert_eq!(link.kind, "Room");
    assert_eq!((link.cost, link.max_floor, link.max_count_local), (1, 1, -1));

    let socket = &link.sockets[0];
    assert_eq!(socket.transform.position.x.to_bits(), 1083179008);
    assert_eq!(socket.transform.rotation.y.to_bits(), 1060439284);
    assert_eq!((socket.male, socket.female), (true, true));
    assert_eq!(socket.kind, "Horizontal");
    assert_eq!(link.volumes[0].size.x, 1.0);
}

/// The sweep predating the walk is the case that has actually happened —
/// `traces/rules-1337-4500-assets2` has the same 145 dungeon prefabs and components on none of
/// them. Without the flag that is indistinguishable from a run that loaded no dungeon folder, and a
/// port would be scored against an empty library.
#[test]
fn a_sweep_without_the_walk_is_distinguishable() {
    let path = write(r#"{"prefabs":[{"name":"a.prefab"}]}"#, "mapx-dungeon-nowalk.json");
    let (walked, prefabs) = read(&path).unwrap();
    assert!(!walked);
    assert!(prefabs.is_empty());
}

/// Reading the decimals is the fault this module exists to prevent, so a bit-less transform is an
/// error rather than a silent downgrade — same rule as `placementmatrix`.
#[test]
fn a_transform_without_bits_is_refused() {
    let text = RECORD.replace(r#""x": 4.5, "y": 0.0, "z": 0.0, "bits": [1083179008, 0, 0]"#, r#""x": 4.5"#);
    let path = write(&text, "mapx-dungeon-nobits.json");
    assert!(read(&path).unwrap_err().contains("raw-bit"));
}

/// The fixtures above are hand-written from what the capture looked like, which proves the reader
/// against my reading of it and not against the file. This one reads the real sweep.
///
/// Structural assertions only, deliberately: the counts in a capture move with the game build and a
/// test that pins them fails for the wrong reason. `traces/25675327-4500-1337-rules` is collected,
/// not committed; `25675327-4500-1337-assetrules` predates the probe's `bits` output and fails `read`.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn the_real_sweep_parses() {
    let path = crate::testkit::trace("25675327-4500-1337-rules/assetrules.json");

    let (walked, prefabs) = read(&path).expect("the dungeon sweep parses");
    assert!(walked, "this trace exists to carry the walk");
    assert!(!prefabs.is_empty(), "the walk ran and found nothing — that is the §7 blocker, not a pass");

    // The entrance side, which a folder-gated walk cannot carry: an entrance is a monument and
    // lives in no dungeon folder. Both stages filter these by their own ConnectionType, so a
    // capture without them says nothing about where a dungeon starts.
    let connects: Vec<&str> = prefabs
        .iter()
        .flat_map(|(_, c)| &c.path_connects)
        .map(|(_, kind)| kind.as_str())
        .collect();
    assert!(
        connects.contains(&"Tunnel") && connects.contains(&"UnderwaterLab"),
        "no Tunnel/UnderwaterLab path connects — this sweep predates the ungated walk"
    );

    let sockets: usize = prefabs
        .iter()
        .flat_map(|(_, c)| &c.base_links)
        .map(|link| link.sockets.len())
        .sum();
    assert!(sockets > 0, "base links without sockets place nothing");
    // Every socket transform came off a `bits` array or `read` would have failed; this catches the
    // subtler case of a well-formed record whose numbers are nonsense.
    for (name, components) in &prefabs {
        for link in &components.base_links {
            for socket in &link.sockets {
                let p = socket.transform.position;
                assert!(p.x.is_finite() && p.y.is_finite() && p.z.is_finite(), "{name} socket position");
                assert!(
                    !matches!(socket.kind.as_str(), ""),
                    "{name} socket has no type, so GetRotationList would return null"
                );
            }
        }
    }
}

/// The socket type picks a rotation list and, for `Vertical`, adds a floor. An unrecognised value
/// must stay unrecognised rather than defaulting into one of the three.
#[test]
fn the_socket_type_is_kept_verbatim() {
    let text = RECORD.replace(r#""type": "Horizontal""#, r#""type": "Diagonal""#);
    let path = write(&text, "mapx-dungeon-socket-type.json");
    let (_, prefabs) = read(&path).unwrap();
    assert_eq!(prefabs[0].1.base_links[0].sockets[0].kind, "Diagonal");
}
