use super::*;

fn dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("mapx-dungeonrun-{name}"));
    let _ = std::fs::remove_dir_all(&path);
    path
}

fn write(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

fn placed(name: &str, position: [f32; 3], rotation: [f32; 4]) -> String {
    format!(
        r#"{{"name":"{name}","position":[{},{},{}],"rotation":[{},{},{},{}]}}"#,
        position[0], position[1], position[2], rotation[0], rotation[1], rotation[2], rotation[3]
    )
}

#[test]
fn a_grid_entrance_from_another_world_is_a_mismatch_not_a_note() {
    let root = dir("grid");
    let here = placed("entrance_monuments_a", [33.0, 4.5, 84.0], [0.0, 0.73, 0.0, 0.68]);
    write(&root.join("landmarks.json"), &format!(r#"{{"dungeonGridEntrances":[{here}]}}"#));

    let same = Placement {
        name: "entrance_monuments_a".to_string(),
        position: v3(33.0, 4.5, 84.0),
        rotation: quat(0.0, 0.73, 0.0, 0.68),
    };
    let check = check_grid(std::slice::from_ref(&same), &root).unwrap();
    assert!(check.mismatches.is_empty(), "{:?}", check.mismatches);
    assert_eq!(check.checked, 1);

    let moved = Placement { position: v3(33.0, 4.5, 85.0), ..same.clone() };
    let check = check_grid(&[moved], &root).unwrap();
    assert!(check.mismatches[0].contains("different transform"), "{:?}", check.mismatches);

    let extra = Placement { name: "entrance_monuments_b".to_string(), ..same.clone() };
    let check = check_grid(&[same, extra], &root).unwrap();
    assert!(check.mismatches[0].contains("1 entrances here, 2 borrowed"), "{:?}", check.mismatches);
    let _ = std::fs::remove_dir_all(&root);
}

/// A capture that predates the entrance dump cannot arbitrate, and must say so rather than read as
/// agreement — `uncheckable` and "zero mismatches" are the two things easiest to confuse here.
#[test]
fn a_boundary_without_entrances_is_uncheckable_not_clean() {
    let root = dir("blind");
    write(&root.join("landmarks.json"), r#"{"monuments":[]}"#);
    let check = check_grid(
        &[Placement {
            name: "entrance_monuments_a".to_string(),
            position: v3(0.0, 0.0, 0.0),
            rotation: quat(0.0, 0.0, 0.0, 1.0),
        }],
        &root,
    )
    .unwrap();
    assert!(check.mismatches.is_empty());
    assert!(check.uncheckable.is_some());
    assert!(check.into_result("grid entrances").unwrap().unwrap().contains("unchecked"));
    let _ = std::fs::remove_dir_all(&root);
}

/// The `(0, 8, 0)` offset is the whole of the base check, so a wrong lab must not pass it.
#[test]
fn a_base_entrance_must_sit_eight_metres_above_a_monument_here() {
    let root = dir("base");
    let lab = placed(
        "assets/bundled/prefabs/autospawn/monument/underwater_lab/underwater_lab_a.prefab",
        [478.8438, -49.9907951, -382.600861],
        [0.0, 0.44070375, 0.0, 0.8976526],
    );
    let other = placed("harbor_2", [34.55, 0.73, 130.59], [0.0, 0.1, 0.0, 0.99]);
    write(&root.join("landmarks.json"), &format!(r#"{{"monuments":[{other},{lab}]}}"#));

    let entrance = Placement {
        name: "moonpool_1200x1500_1way".to_string(),
        position: v3(478.8438, -41.9907951, -382.600861),
        rotation: quat(0.0, 0.44070375, 0.0, 0.8976526),
    };
    assert!(check_base(std::slice::from_ref(&entrance), &root).unwrap().mismatches.is_empty());

    // Right offset, wrong rotation — a second lab at the same depth would look like this.
    let turned = Placement { rotation: quat(0.0, 0.5, 0.0, 0.866), ..entrance.clone() };
    assert!(!check_base(&[turned], &root).unwrap().mismatches.is_empty());

    // Two entrances cannot both claim the one lab.
    let check = check_base(&[entrance.clone(), entrance], &root).unwrap();
    assert_eq!(check.mismatches.len(), 1, "{:?}", check.mismatches);
    let _ = std::fs::remove_dir_all(&root);
}

/// The completeness half. Two captures that disagree about the monuments cannot be trusted to
/// agree about which of them carry a `DungeonBaseInfo`.
#[test]
fn the_source_must_agree_about_the_monuments() {
    let root = dir("source");
    let lab = placed("underwater_lab_a", [478.8, -49.9, -382.6], [0.0, 0.44, 0.0, 0.89]);
    let harbor = placed("harbor_2", [34.55, 0.73, 130.59], [0.0, 0.1, 0.0, 0.99]);
    let here = root.join("here/snapshots/101-PlaceMonuments");
    write(&here.join("landmarks.json"), &format!(r#"{{"monuments":[{harbor},{lab}]}}"#));

    // No boundary of that name at the source: unproven, not wrong.
    let check = check_source_monuments(&here, &root.join("there")).unwrap();
    assert!(check.uncheckable.is_some());

    let there = root.join("there/snapshots/101-PlaceMonuments");
    write(&there.join("landmarks.json"), &format!(r#"{{"monuments":[{harbor},{lab}]}}"#));
    assert!(check_source_monuments(&here, &root.join("there")).unwrap().mismatches.is_empty());

    // One monument short there — the shape an entrance missing from the borrow would take.
    write(&there.join("landmarks.json"), &format!(r#"{{"monuments":[{harbor}]}}"#));
    let check = check_source_monuments(&here, &root.join("there")).unwrap();
    assert!(check.mismatches[0].contains("2 monuments here, 1 there"), "{:?}", check.mismatches);
    let _ = std::fs::remove_dir_all(&root);
}

/// The offset holds across every capture that has both files. This is the test that would catch the
/// game re-authoring the moonpool child, which is the one way the derivation silently rots.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn the_base_offset_holds_on_every_trace_that_can_answer() {
    let traces = crate::testkit::traces();
    let mut answered = 0;
    for entry in std::fs::read_dir(&traces).unwrap().filter_map(Result::ok) {
        let trace = entry.path();
        if !trace.join("dungeon.json").is_file() {
            continue;
        }
        let text = std::fs::read_to_string(trace.join("dungeon.json")).unwrap();
        let parsed = json::parse(&text).unwrap();
        let Some(record) = parsed
            .array()
            .iter()
            .find(|e| e.get("class").and_then(Value::string) == Some("GenerateDungeonBase"))
        else {
            continue;
        };
        let borrowed: Vec<Placement> = record
            .get("entrances")
            .map(Value::array)
            .unwrap_or_default()
            .iter()
            .filter_map(placement)
            .collect();
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(trace.join("snapshots"))
            .map(|read| {
                read.filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name().is_some_and(|n| {
                            n.to_string_lossy().contains("GenerateDungeonBase")
                        }) && p.join("landmarks.json").is_file()
                    })
                    .collect()
            })
            .unwrap_or_default();
        dirs.sort();
        let Some(boundary_dir) = dirs.first() else { continue };
        let check = check_base(&borrowed, boundary_dir).unwrap();
        assert!(
            check.mismatches.is_empty(),
            "{}: {:?}",
            trace.display(),
            check.mismatches
        );
        assert_eq!(check.checked, borrowed.len());
        answered += 1;
    }
    // One dungeon capture per reference world (25675327-1000-12345, 25675327-4500-1337).
    assert!(answered >= 2, "only {answered} traces could answer; expected the dungeon captures");
}
