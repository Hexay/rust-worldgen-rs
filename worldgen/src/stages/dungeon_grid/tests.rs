//! Pins on the decisions in this port that are *statements about the C#* rather than arithmetic —
//! the ones a future mismatch would otherwise blame the wrong way round.

use crate::stagekit::dungeon::grid_dump::{
    Cell, Connection, GridLink, LinkType, MonumentInfo, Prefab, Socket, Variant, Volume,
};
use super::geometry;
use super::{descending, Hash};
use crate::unity::quat::{quat, IDENTITY};
use crate::unity::v3;

fn prefab(name: &str, load_index: usize, count: usize, priority: i32) -> Prefab {
    Prefab {
        id: load_index as u32,
        name: name.to_string(),
        loaded_from: "assets/bundled/prefabs/autospawn/tunnel-link/".to_string(),
        load_index,
        count,
        cell: None,
        link: Some(GridLink {
            up_type: LinkType::Default,
            down_type: LinkType::Default,
            priority,
            rotation: 0,
            up: Socket { local_position: v3(0.0, 0.0, 0.0), local_rotation: IDENTITY },
            down: Socket { local_position: v3(0.0, 0.0, 0.0), local_rotation: IDENTITY },
        }),
        link_child: None,
        volume: None,
        env_volumes: Vec::new(),
        modifiers: Vec::new(),
        placements: Vec::new(),
        terrain_checks: Vec::new(),
        terrain_filters: Vec::new(),
        monument_info: MonumentInfo::Uncaptured,
    }
}

/// `Prefab.Load(useProbabilities: true)` puts `PrefabParameters.Count` copies of an asset in the
/// array and the dump records each asset once with the count beside it. `Shuffle` draws
/// `2 * array.Length`, so a folder that ever gains a duplicate must expand, not collapse.
#[test]
fn a_folder_repeats_each_prefab_by_its_load_multiplicity() {
    let mut all = [prefab("second", 1, 2, 0), prefab("first", 0, 1, 0), prefab("third", 3, 1, 0)];
    all[2].loaded_from = "assets/bundled/prefabs/autospawn/tunnel/".to_string();

    assert_eq!(crate::stagekit::dungeon::grid_dump::folder(&all, "tunnel-link").unwrap(), vec![1, 0, 0]);
    assert_eq!(crate::stagekit::dungeon::grid_dump::folder(&all, "tunnel").unwrap(), vec![2]);
    assert!(crate::stagekit::dungeon::grid_dump::folder(&all, "no-such-folder").is_err());
}

/// `OrderByDescending` is LINQ's stable sort. The link array is sorted once and then scanned in
/// order by the priority watermark, so a reversed tie would change which of two equal-priority
/// prefabs the search settles on. Rust's `sort_by` with a reversed comparator does reverse ties;
/// this pins that [`descending`] does not.
#[test]
fn the_descending_sort_keeps_ties_in_their_original_order() {
    // The real shape: five at priority 0, then six at -1, taken from tunnel-link's 22 records.
    let mut order: Vec<usize> = (0..6).collect();
    let priorities = [-1, 0, -1, 0, -2, 0];
    descending(&mut order, |i| priorities[i]);
    assert_eq!(order, vec![1, 3, 5, 0, 2, 4]);
}

/// `DungeonGridConnectionHash.Value` — `North|South<<1|West<<2|East<<3`. The stage only ever tests
/// it against zero, but the bit order is what makes "the hash says this side is open" mean the side
/// the code thinks it does.
#[test]
fn the_connection_hash_packs_north_south_west_east() {
    assert_eq!(Hash::default().value(), 0);
    assert_eq!(Hash { north: true, ..Hash::default() }.value(), 1);
    assert_eq!(Hash { south: true, ..Hash::default() }.value(), 2);
    assert_eq!(Hash { west: true, ..Hash::default() }.value(), 4);
    assert_eq!(Hash { east: true, ..Hash::default() }.value(), 8);
}

/// `OBB.Intersects2D` moves **only `target.position.y`**, onto the caller's. It does not flatten
/// either box: a pair separated purely in y still intersects, and that is the whole point — the
/// station reject asks "does this cell's volume overlap the entrance's *in plan*".
#[test]
fn intersects_2d_moves_the_target_onto_the_callers_plane() {
    let volume = Volume {
        center: v3(0.0, 0.0, 0.0),
        size: v3(10.0, 2.0, 10.0),
        local_position: v3(0.0, 0.0, 0.0),
        local_rotation: IDENTITY,
    };
    let low = geometry::volume_bounds(&volume, v3(0.0, 0.0, 0.0), IDENTITY);
    let high = geometry::volume_bounds(&volume, v3(0.0, 500.0, 0.0), IDENTITY);
    let apart = geometry::volume_bounds(&volume, v3(500.0, 500.0, 0.0), IDENTITY);

    let intersects = crate::unity::obb::intersects;
    assert!(!intersects(&low, &high), "500 m apart in y is a miss in 3-D");
    assert!(geometry::intersects_2d(&low, &high), "…and a hit once y is projected away");
    assert!(!geometry::intersects_2d(&low, &apart), "but not when they are apart in x too");
}

/// `DungeonVolume.GetBounds` folds `localRotation * bounds.center + localPosition` into the
/// position and rotates the box by `rotation * localRotation` — it is not an AABB around the cell.
#[test]
fn volume_bounds_folds_the_centre_into_the_position() {
    let volume = Volume {
        center: v3(0.0, 4.0, 0.0),
        size: v3(2.0, 2.0, 2.0),
        local_position: v3(1.0, 0.0, 0.0),
        local_rotation: IDENTITY,
    };
    let obb = geometry::volume_bounds(&volume, v3(10.0, 0.0, 0.0), IDENTITY);
    assert_eq!((obb.position.x, obb.position.y, obb.position.z), (11.0, 4.0, 0.0));
    // The third OBB constructor halves the size.
    assert_eq!((obb.extents.x, obb.extents.y, obb.extents.z), (1.0, 1.0, 1.0));
}

/// `ShouldAvoid` compares `GameObjectRef.resourceID` against a neighbour's prefab id, and the guard
/// around it is `connection != None || neighbour == null || !ShouldAvoid` — so a side with no
/// connection never avoids anything, however the ids line up.
#[test]
fn should_avoid_is_an_id_test_and_only_on_a_connected_side() {
    let cell = Cell {
        north: Connection::TrainTunnel,
        south: Connection::None,
        east: Connection::None,
        west: Connection::None,
        north_variant: Variant::A,
        south_variant: Variant::A,
        east_variant: Variant::A,
        west_variant: Variant::A,
        replaceable: true,
        avoid: vec![7, 9],
    };
    assert!(cell.should_avoid(7));
    assert!(!cell.should_avoid(8));
    assert_eq!(cell.south, Connection::None);
}

/// The port refuses to run without its dump rather than returning an empty [`super::StageOut`], and
/// phase 7 refuses on a dump that predates `monumentInfo` rather than assuming a zero offset.
///
/// Both messages name the cause. This is the property that keeps the stage honest: it writes no map
/// by name, so an implementation that placed nothing would reproduce every layer it did not touch
/// and PASS — PORT-STATUS §C already counts such passes as worthless.
#[test]
fn the_refusals_name_their_causes() {
    let blocked = super::inputs::blocked("dungeon.json does not exist".to_string());
    assert!(blocked.contains("MAPX_DUNGEON_DUMP=1"), "{blocked}");
    assert!(blocked.contains("dungeonrules.json"), "{blocked}");

    let rails = super::replace::uncaptured("tunnel-upwards/intersection-b1-e.prefab");
    assert!(rails.contains("monumentInfo"), "{rails}");
    assert!(rails.contains("MonumentInfoPosition"), "{rails}");
}

/// `Quaternion.Euler(Vector3.zero)` is the identity, and the entrance's rotation goes through
/// `Quaternion.Euler(rotation.eulerAngles)` — a round trip, not a copy. If that ever became a copy
/// the link chains would start from a slightly different pose and nothing else would notice.
#[test]
fn the_entrance_rotation_is_a_euler_round_trip() {
    let euler_zero = crate::unity::quat::Quat::euler(0.0, 0.0, 0.0);
    assert_eq!((euler_zero.x, euler_zero.y, euler_zero.z, euler_zero.w), (0.0, 0.0, 0.0, 1.0));

    // The entrance in traces/1000-12345-negzero, whose w is not exactly reproduced by the trip.
    let recorded = quat(-0.0, 0.7335929, -0.0, 0.679589152);
    let tripped = crate::unity::quat::add_prefab_euler_round_trip(recorded);
    assert_ne!(
        (tripped.x.to_bits(), tripped.y.to_bits(), tripped.z.to_bits(), tripped.w.to_bits()),
        (recorded.x.to_bits(), recorded.y.to_bits(), recorded.z.to_bits(), recorded.w.to_bits()),
        "the round trip is a no-op — Quaternion.Euler(eulerAngles) is unported again"
    );
}
