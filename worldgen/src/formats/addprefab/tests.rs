use super::*;

fn added(category: &str, id: u32, euler: Vec3) -> Added {
    Added {
        category: category.into(),
        id,
        position: v3(1.0, 2.0, 3.0),
        euler,
        rotation: None,
        scale: v3(1.0, 1.0, 1.0),
    }
}

/// The serialised record holds `rotation.eulerAngles`, so a stage hands over the raw quaternion and
/// this is the only place that converts. A stage that had already round-tripped would arrive here
/// with a different quaternion and the same angles, which is exactly why the conversion cannot live
/// at the call site.
#[test]
fn new_stores_the_euler_angles_of_the_raw_rotation() {
    let raw = Quat::euler(0.0, 274.376984, 0.0);
    let record = Added::new("Monument", 7, v3(1.0, 2.0, 3.0), raw, v3(1.0, 1.0, 1.0));
    assert!(differing_axes(record.euler, raw.euler_angles(), Fidelity::Bits).is_empty());
    assert_eq!(record.category, "Monument");
    assert_eq!(record.id, 7);
}

/// `PlaceMonumentsOffshore` and the decor placers produce pure-yaw rotations whose x and z come back
/// as `-0.0`. The `.map` writer emits a
/// field for a negative zero and omits it for a positive one, so losing the sign here is a byte
/// difference, not a rounding one.
#[test]
fn a_negative_zero_survives_the_map_conversion() {
    let record = added("Decor", 1, v3(-0.0, 90.0, -0.0));
    let back = Added::from_map(&record.to_map());
    assert_eq!(back.euler.x.to_bits(), (-0.0f32).to_bits());
    assert_eq!(back.euler.z.to_bits(), (-0.0f32).to_bits());
}

/// Against `prefabs.json`, which since `NegativeZeroConverter` writes the sign, a `-0.0` where the
/// dump holds `0.0` is a real disagreement. Against a `.map` it is not a disagreement at all,
/// because the writer omits a zero-valued component either way, and reporting it there would be
/// misses that no output byte can express.
#[test]
fn a_signed_zero_is_a_miss_in_the_dump_and_invisible_in_the_map() {
    let ours = added("Decor", 1, v3(-0.0, 90.0, 0.0));
    let truth = added("Decor", 1, v3(0.0, 90.0, 0.0));
    assert_eq!(diff("Decor", &[&ours], &[&truth], Fidelity::Bits), 1);
    assert_eq!(diff("Decor", &[&ours], &[&truth], Fidelity::Serialised), 0);
    // A real difference is still a miss under either, or the relaxation would have swallowed one.
    let moved = added("Decor", 1, v3(1e-45, 90.0, 0.0));
    assert_eq!(diff("Decor", &[&moved], &[&truth], Fidelity::Serialised), 1);
}

/// The claim the leniency rests on: the container really does encode both signs of zero the same
/// way, so `Fidelity::Serialised` is a fact about the file and not a tolerance.
#[test]
fn the_map_writer_cannot_express_the_sign_of_a_zero() {
    let world = |euler: Vec3| crate::formats::mapfile::WorldData {
        prefabs: vec![added("Decor", 1, euler).to_map()],
        ..Default::default()
    };
    let negative = crate::formats::mapfile::proto::serialize(&world(v3(-0.0, 90.0, -0.0)));
    let positive = crate::formats::mapfile::proto::serialize(&world(v3(0.0, 90.0, 0.0)));
    assert_eq!(negative, positive);
    // And it is only the zero: a real value still moves the bytes.
    assert_ne!(negative, crate::formats::mapfile::proto::serialize(&world(v3(0.0, 90.5, 0.0))));
}

/// The port is short a stage rather than wrong at a record far more often than the reverse, and the
/// two need different fixes — so a length mismatch reports as a count and does not go on to blame a
/// field on a misaligned pairing.
#[test]
fn a_short_claim_is_a_count_not_a_field() {
    let ours = added("Decor", 1, v3(0.0, 0.0, 0.0));
    let truth = added("Decor", 2, v3(0.0, 0.0, 0.0));
    assert_eq!(diff("Decor", &[&ours], &[&truth, &truth], Fidelity::Bits), 1);
}

/// Slicing by category is what lets a partial port be scored at all: an unported stage drops its own
/// records and shifts every later index in the flat list, but leaves the order within a category it
/// does not write to untouched.
#[test]
fn of_category_keeps_call_order_and_drops_the_rest() {
    let all = vec![
        added("Decor", 1, Vec3::default()),
        added("Monument", 2, Vec3::default()),
        added("Decor", 3, Vec3::default()),
    ];
    let ids: Vec<u32> = of_category(&all, "Decor").iter().map(|a| a.id).collect();
    assert_eq!(ids, vec![1, 3]);
    assert_eq!(categories(&all), vec![("Decor".to_string(), 2), ("Monument".to_string(), 1)]);
}

/// Every capture of one world must serialise the same prefab list, or nothing downstream of this
/// module means anything — the emit substitutes the port's records into a `.map` written by a
/// *different* run of the same world.
///
/// Keyed on [`crate::formats::runstate::vintage`] and **not** on the directory name: a build change really
/// does move this file, so a key
/// that dropped the build would borrow another world's answer. That the key carries the build is
/// pinned by `runstate::tests::a_different_build_is_a_different_world`; a one-build corpus cannot.
///
/// Asserts a floor on how many captures answered and that at least one world was compared across
/// two captures (`25675327-4500-1337` and its `-assetrules` sibling), so a corpus that stops carrying
/// `prefabs.json` fails here instead of passing vacuously. Compares by bits, except that captures predating
/// `NegativeZeroConverter` cannot record the sign of a zero — see [`crate::formats::runstate`] — so a
/// `0.0` where a newer capture has `-0.0` is skipped rather than counted.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn every_capture_of_one_world_serialises_the_same_prefabs() {
    let entries = std::fs::read_dir(crate::testkit::traces()).expect("the corpus is readable");
    let mut dirs: Vec<std::path::PathBuf> =
        entries.filter_map(|entry| entry.ok().map(|entry| entry.path())).collect();
    dirs.sort();

    let mut worlds: Vec<(crate::formats::runstate::Vintage, String, Vec<Added>)> = Vec::new();
    let (mut answered, mut compared) = (0, 0);
    for dir in &dirs {
        let (Ok(vintage), Ok(records)) = (crate::formats::runstate::vintage(dir), read(dir)) else { continue };
        answered += 1;
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        match worlds.iter().find(|(seen, ..)| *seen == vintage) {
            None => worlds.push((vintage, name, records)),
            Some((_, first, want)) => {
                compared += 1;
                assert_eq!(records.len(), want.len(), "{name} vs {first}: record count");
                for (index, (a, b)) in records.iter().zip(want).enumerate() {
                    assert_eq!(a.category, b.category, "{name} vs {first}: prefab {index} category");
                    assert_eq!(a.id, b.id, "{name} vs {first}: prefab {index} id");
                    assert!(agrees(a.position, b.position), "{name} vs {first}: prefab {index} position");
                    assert!(agrees(a.euler, b.euler), "{name} vs {first}: prefab {index} rotation");
                    assert!(agrees(a.scale, b.scale), "{name} vs {first}: prefab {index} scale");
                }
            }
        }
    }
    // The three build-25675327 captures.
    assert!(answered >= 3, "only {answered} captures carry a readable prefabs.json");
    assert!(compared > 0, "no world has two captures, so nothing was compared");
}

/// Bit equality, except that a pre-converter capture writes `0.0` where the value was `-0.0` and
/// there is no way for it to say otherwise.
fn agrees(ours: Vec3, theirs: Vec3) -> bool {
    [(ours.x, theirs.x), (ours.y, theirs.y), (ours.z, theirs.z)]
        .iter()
        .all(|(a, b)| a.to_bits() == b.to_bits() || (*a == 0.0 && *b == 0.0))
}
