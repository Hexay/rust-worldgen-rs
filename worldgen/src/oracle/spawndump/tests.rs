use super::*;
use crate::unity::v3;

fn spawn(id: u32, name: &str, position: Vec3, rotation: Quat) -> Spawned {
    Spawned { id, name: name.to_string(), position, rotation, scale: v3(1.0, 1.0, 1.0) }
}

/// A record is attributed by the folder its asset path sits in, with the `autospawn/` prefix
/// stripped so it matches the way a stage's own fields spell it.
#[test]
fn folder_of_strips_the_autospawn_prefix() {
    assert_eq!(
        folder_of("assets/bundled/prefabs/autospawn/decor/powerline/powerline_a.prefab"),
        "decor/powerline"
    );
    assert_eq!(
        folder_of("assets/bundled/prefabs/autospawn/power substations/small/power_sub_small_1.prefab"),
        "power substations/small"
    );
    // Not under autospawn: left whole rather than mangled.
    assert_eq!(folder_of("assets/bundled/prefabs/world/ai.prefab"), "assets/bundled/prefabs/world");
}

#[test]
fn a_count_mismatch_is_reported_before_any_field() {
    let a = [spawn(1, "x/a.prefab", v3(0.0, 0.0, 0.0), crate::unity::quat::IDENTITY)];
    assert_eq!(diff(&a, &[], false), 1);
    assert_eq!(diff(&a, &a, false), 0);
}

/// `to_bits()`, not `==`: the two zeroes compare equal under `==` and are different spawns.
#[test]
fn a_negative_zero_position_is_a_difference() {
    let ours = [spawn(1, "x/a.prefab", v3(-0.0, 0.0, 0.0), crate::unity::quat::IDENTITY)];
    let truth = [spawn(1, "x/a.prefab", v3(0.0, 0.0, 0.0), crate::unity::quat::IDENTITY)];
    assert_eq!(diff(&ours, &truth, false),1);
}

/// The three rotation failures are distinguished, because they mean different things: a claim that
/// is not pure yaw never went through `AddPrefab`'s round trip at all.
#[test]
fn rotation_failures_are_told_apart() {
    let at = |q| [spawn(1, "x/a.prefab", v3(0.0, 0.0, 0.0), q)];
    let truth = at(quat(0.0, 0.5, 0.0, 0.866));

    // Same rotation, opposite sign — what a trip through euler canonicalises.
    assert_eq!(diff(&at(quat(0.0, -0.5, 0.0, -0.866)), &truth, false),1);
    // A different rotation entirely.
    assert_eq!(diff(&at(quat(0.1, 0.5, 0.0, 0.866)), &truth, false),1);
    // Pure yaw and equal: no failure.
    assert_eq!(diff(&at(quat(0.0, 0.5, 0.0, 0.866)), &truth, false),0);
}

#[test]
fn an_id_mismatch_stops_that_record_being_compared_further() {
    let ours = [spawn(2, "x/b.prefab", v3(9.0, 9.0, 9.0), crate::unity::quat::IDENTITY)];
    let truth = [spawn(1, "x/a.prefab", v3(0.0, 0.0, 0.0), crate::unity::quat::IDENTITY)];
    // One failure, not three: the wrong prefab is the finding, not its wrong position.
    assert_eq!(diff(&ours, &truth, false),1);
}
