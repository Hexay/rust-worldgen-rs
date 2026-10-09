use super::objects;
use crate::formats::json;

/// `placements` is centre-first, and the two flanks are ±1 — the sign is what makes slot 2 the one
/// that also flips the rotation.
#[test]
fn the_three_basic_slots_are_centre_then_both_flanks() {
    assert_eq!(super::PLACEMENTS, [0.0, -1.0, 1.0]);
}

#[test]
fn the_static_rotations_are_the_cardinal_quarters() {
    let ninety = crate::unity::quat::rot90();
    let forward = crate::unity::v3(0.0, 0.0, 1.0);
    let rotated = ninety.rotate(forward);
    assert!((rotated.x - 1.0).abs() < 1e-6, "90 degrees takes +z to +x, got {rotated:?}");
    assert!(rotated.z.abs() < 1e-6);

    let back = super::rot180().rotate(forward);
    assert!((back.z + 1.0).abs() < 1e-6, "180 degrees reverses, got {back:?}");
}

/// Field defaults matter: an absent `AlignToNormal` is `true`, and reading it as `false` would
/// project every start object's direction into the XZ plane.
#[test]
fn basic_object_defaults_match_the_serialised_class() {
    let value = json::parse(r#"[{"Folder": "decor/busstop"}]"#).expect("parses");
    let objects = objects::basics(Some(&value)).expect("reads");
    assert_eq!(objects.len(), 1);
    assert!(objects[0].align_to_normal);
    assert!(objects[0].height_to_terrain);
    assert_eq!(objects[0].placement, objects::Placement::Center);
    assert_eq!(objects[0].offset, 0.0);
}

#[test]
fn a_side_object_reads_its_side_and_alignment() {
    let value = json::parse(
        r#"[{"Folder": "decor/roadside", "Side": "Any", "Alignment": "Inward",
             "Density": 0.5, "Distance": 25.0, "Offset": 0.0}]"#,
    )
    .expect("parses");
    let objects = objects::sides(Some(&value)).expect("reads");
    assert_eq!(objects[0].side, objects::Side::Any);
    assert_eq!(objects[0].alignment, objects::Alignment::Inward);
    assert_eq!(objects[0].density, 0.5);
}

mod sequence {
    use crate::prefab::assetrules::SequenceRule::{Powerline, PowerlinePlatform};
    use crate::prefab::assetrules::{LoadedPrefab, SequenceRule};

    fn prefab(rule: Option<SequenceRule>) -> LoadedPrefab {
        LoadedPrefab {
            id: 0,
            name: String::new(),
            local_rotation: [0.0, 0.0, 0.0, 1.0],
            local_scale: [1.0; 3],
            anchors: Vec::new(),
            decor: Vec::new(),
            modifiers: Vec::new(),
            placements: Vec::new(),
            sequence: rule,
        }
    }

    /// Index 0 is a platform, index 1 a pylon — the two the alternation swaps between.
    fn folder() -> Vec<LoadedPrefab> {
        vec![prefab(Some(PowerlinePlatform)), prefab(Some(Powerline))]
    }

    #[test]
    fn a_pylon_becomes_a_platform_at_the_start_and_the_end() {
        let folder = folder();
        assert_eq!(super::super::march::replacement(&folder, 1, &[], 10, 0), 0, "first");
        assert_eq!(super::super::march::replacement(&folder, 1, &[0, 1], 10, 9), 0, "last");
    }

    #[test]
    fn a_pylon_stays_a_pylon_in_the_middle_of_a_short_run_of_pylons() {
        let folder = folder();
        assert_eq!(super::super::march::replacement(&folder, 1, &[0, 1], 10, 5), 1);
    }

    /// Two plain pylons since the last platform forces the third back to a platform.
    #[test]
    fn two_pylons_since_the_last_platform_force_a_platform() {
        let folder = folder();
        assert_eq!(super::super::march::replacement(&folder, 1, &[0, 1, 1], 10, 5), 0);
    }

    /// A run shorter than three towers is all platforms turned into pylons.
    #[test]
    fn a_short_run_turns_platforms_into_pylons() {
        let folder = folder();
        assert_eq!(super::super::march::replacement(&folder, 0, &[], 2, 0), 1);
    }

    /// A prefab with no PathSequencePowerline is never replaced and never counted.
    #[test]
    fn an_unsequenced_prefab_is_left_alone() {
        let folder = vec![prefab(None), prefab(None)];
        assert_eq!(super::super::march::replacement(&folder, 1, &[], 10, 0), 1);
    }
}

/// The shoulder step must narrow once, not twice. This triple is one where the two spellings land
/// on adjacent floats.
#[test]
fn the_shoulder_step_narrows_once() {
    let (axis, normal, signed) = (513.31042f32, -0.70289904f32, 12.465616f32);
    let twice = axis + normal * signed;
    let once = super::march::shoulder(axis, normal, signed);
    assert_ne!(twice.to_bits(), once.to_bits(), "the triple no longer separates the spellings");
    assert_eq!(once, (axis as f64 + normal as f64 * signed as f64) as f32);
}

/// An empty array is a stage with no objects of that kind, not an error.
#[test]
fn an_empty_array_reads_as_no_objects() {
    let value = json::parse("[]").expect("parses");
    assert!(objects::basics(Some(&value)).expect("reads").is_empty());
    assert!(objects::paths(None).expect("reads").is_empty());
}
