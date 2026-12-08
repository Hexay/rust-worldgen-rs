//! What can be pinned without a capture.
//!
//! None of these scores the stage. They pin the decisions in the port that are *statements about
//! the C#* rather than arithmetic — the ones a capture would otherwise blame the wrong way round —
//! plus the fact that the boundary the stage is scored against is not vacuous.

use super::assemble::{descending, dotnet_compare, first_unported};
use crate::stagekit::dungeon::base_dump::{self, SocketType};
use super::place::socket_floor;
use super::Segment;
use crate::unity::quat::quat;
use crate::unity::v3;

fn segment(x: f32) -> Segment {
    Segment {
        position: v3(x, 0.0, 0.0),
        rotation: quat(0.0, 0.0, 0.0, 1.0),
        prefab: None,
        link: None,
        score: 0,
        cost: 0,
        floor: 0,
        origin: super::Origin::default(),
    }
}

fn prefab(name: &str, unported: bool) -> base_dump::Prefab {
    base_dump::Prefab {
        id: 0,
        name: name.to_string(),
        loaded_from: String::new(),
        load_index: 0,
        count: 1,
        link: None,
        transition: None,
        env_volumes: Vec::new(),
        modifiers: Vec::new(),
        has_unported_rules: unported,
    }
}

fn slot(name: &str, load_index: usize, count: usize) -> base_dump::Prefab {
    base_dump::Prefab {
        loaded_from: "assets/bundled/prefabs/autospawn/underwater-lab-segment/".to_string(),
        load_index,
        count,
        ..prefab(name, false)
    }
}

/// The guard is scoped to the prefabs this instance indexes, and that narrowing must not decay into
/// a skip: a gate on an **indexed** prefab is still a hard stop.
///
/// Both halves matter. Without the first assert the guard would be back to scanning the whole file
/// and blocking on folders the run never loads; without the second it would have stopped guarding
/// anything at all, and either failure mode reads as "the stage works".
#[test]
fn the_unported_rule_guard_covers_indexed_prefabs_and_only_those() {
    let all = [prefab("indexed/clean", false), prefab("elsewhere/gated", true), prefab("indexed/gated", true)];
    let refs: Vec<&base_dump::Prefab> = all.iter().collect();

    // Index 1 is the unrelated folder — out of scope, so it must not stop the run.
    assert!(first_unported(&refs, &[0]).is_none());

    // The same prefab once it IS indexed still stops the run, and the message names it.
    let found = first_unported(&refs, &[0, 2]).expect("an indexed gated prefab must be a stop");
    assert_eq!(found.name, "indexed/gated");
}

/// `Prefab.Load(useProbabilities: true)` puts `PrefabParameters.Count` copies of an asset in the
/// array; the dump records each asset once with that count beside it. Rebuilding the array without
/// the copies is not a rounding error — it is a different array, and `Shuffle` draws
/// `2 * array.Length` randoms, so every draw after the first shuffle lands somewhere else.
#[test]
fn a_folder_repeats_each_prefab_by_its_load_multiplicity() {
    let mut all = [
        slot("second", 1, 2),
        slot("first", 0, 1),
        slot("third", 3, 1),
        prefab("elsewhere", false),
    ];
    all[3].loaded_from = "assets/bundled/prefabs/autospawn/other/".to_string();
    let refs: Vec<&base_dump::Prefab> = all.iter().collect();

    // Indices into `refs`, in load order, `second` twice — and the fourth prefab is another folder.
    assert_eq!(base_dump::folder(&refs, "underwater-lab-segment").unwrap(), vec![1, 0, 0, 2]);
    assert!(base_dump::folder(&refs, "no-such-folder").is_err());
}

/// `Quaternion.FromToRotation` goes through a 3x3 matrix, so the layout handed to
/// `MatrixToQuaternion` decides whether the result is the rotation or its inverse — a transposition
/// that reads only as "the rotations are wrong" in a segment score.
#[test]
fn from_to_rotation_maps_from_onto_to() {
    let cases = [
        (v3(0.0, 0.0, 1.0), v3(1.0, 0.0, 0.0)),
        (v3(0.3, -0.5, 0.81), v3(-0.2, 0.9, 0.4)),
        // Parallel and antiparallel both take the double-reflection arm.
        (v3(0.0, 0.0, 1.0), v3(0.0, 0.0, 1.0)),
        (v3(0.0, 0.0, 1.0), v3(0.0, 0.0, -1.0)),
        (v3(1.0, 0.0, 0.0), v3(-1.0, 0.0, 0.0)),
    ];
    for (from, to) in cases {
        let rotated = crate::unity::obb::from_to_rotation(from, to).rotate(from.normalized());
        let target = to.normalized();
        let error = (rotated - target).sqr_magnitude();
        assert!(error < 1e-10, "{from:?} -> {to:?} landed on {rotated:?}, error {error}");
    }
    // A zero-length argument is the `Vector3f::epsilon` guard, not a NaN.
    let identity = crate::unity::obb::from_to_rotation(v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 1.0));
    assert_eq!((identity.x, identity.y, identity.z, identity.w), (0.0, 0.0, 0.0, 1.0));
}

/// `GetSocketFloor` returns 1 only for `Vertical`. A pillar looks like a vertical joint and is not
/// one — getting this wrong lets the search climb a floor per pillar and blows the `floors` cap.
#[test]
fn only_a_vertical_socket_changes_floor() {
    assert_eq!(socket_floor(SocketType::Vertical), 1);
    assert_eq!(socket_floor(SocketType::Horizontal), 0);
    assert_eq!(socket_floor(SocketType::Pillar), 0);
}

/// `OrderByDescending` is stable, and the stage sorts *before* bolting entrances onto the two
/// extremes — so a tie decides which segment an entrance attaches to. Rust's default `sort_by` on
/// a reversed comparator would reverse ties; this pins that it does not.
#[test]
fn the_descending_sort_keeps_ties_in_their_original_order() {
    let mut list = vec![segment(0.0), segment(1.0), segment(2.0), segment(3.0)];
    // Keys 1, 1, 0, 1 — the three ones must come out as 0.0, 1.0, 3.0.
    descending(&mut list, |s| if s.position.x == 2.0 { 0.0 } else { 1.0 });
    let order: Vec<f32> = list.iter().map(|s| s.position.x).collect();
    assert_eq!(order, vec![0.0, 1.0, 3.0, 2.0]);
}

/// `Comparer<float>.Default` sorts NaN below every number and treats `-0.0` and `0.0` as equal.
/// `f32::total_cmp` does neither, and `partial_cmp` has no answer at all.
#[test]
fn the_comparator_is_dotnets_and_not_total_ordering() {
    use std::cmp::Ordering;
    assert_eq!(dotnet_compare(f32::NAN, 0.0), Ordering::Less);
    assert_eq!(dotnet_compare(0.0, f32::NAN), Ordering::Greater);
    assert_eq!(dotnet_compare(f32::NAN, f32::NAN), Ordering::Equal);
    assert_eq!(dotnet_compare(-0.0, 0.0), Ordering::Equal);
    assert_eq!(f32::total_cmp(&-0.0, &0.0), Ordering::Less, "total_cmp disagrees, as expected");
}

/// The port refuses to run without its dump rather than returning an empty [`StageOut`].
///
/// This is the property that keeps the stage honest: `GenerateDungeonBase` writes no map by name,
/// so an implementation that placed nothing would reproduce every layer it did not touch and PASS.
/// PORT-STATUS §C already carries such passes and calls them vacuous.
#[test]
fn the_blocked_message_names_the_dump_and_the_env_var() {
    let message = super::stage::blocked("dungeon.json does not exist".to_string());
    assert!(message.contains("MAPX_DUNGEON_DUMP=1"), "{message}");
    assert!(message.contains("dungeonrules.json"), "{message}");
}

/// The boundary this stage will be scored against is **not** vacuous — the spawned prefabs'
/// `TerrainModifier`s set topology bit 1024.
///
/// Without this the port's eventual PASS would be unreadable: a stage whose input and output
/// snapshots are byte-identical cannot distinguish "correct" from "did nothing", which is exactly
/// the trap `powerline_topology` documents.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn the_stage_leaves_a_topology_delta_a_diff_can_score() {
    for (name, _) in crate::testkit::WORLDS {
        let trace = crate::testkit::port_trace(name);
        let after = crate::testkit::stage(&trace, "GenerateDungeonBase");
        // Its input: the `-in` boundary, else the last snapshot before it, whatever stage wrote that.
        let snapshots = trace.join("snapshots");
        let before = crate::formats::snapshots::snapshot_dir(&snapshots, "-GenerateDungeonBase-in")
            .or_else(|| crate::formats::snapshots::snapshot_before(&snapshots, "-GenerateDungeonBase"))
            .unwrap_or_else(|| panic!("{name}: no snapshot before GenerateDungeonBase"));
        let read = |dir: &std::path::Path| std::fs::read(dir.join("topology.bin")).unwrap();
        let (input, output) = (read(&before), read(&after));
        assert_eq!(input.len(), output.len(), "{name}: topology maps differ in size");
        let changed = input.chunks(4).zip(output.chunks(4)).filter(|(a, b)| a != b).count();
        assert!(changed > 0, "{name}: the stage changed no topology cell — the boundary is vacuous");
        eprintln!("{name}: {changed} topology cells changed");
    }
}
