use super::*;

/// The Harbors entrance: `CellSize` 216, `LinkRadius` 3, `LinkHeight` 1.5.
fn harbor() -> DungeonEntrance {
    DungeonEntrance {
        position: v3(0.0, 0.0, 0.0),
        min_distance: 540.0,
        link_height: 1.5,
        link_radius: 3.0,
        cell_size: 216,
    }
}

/// At 4500 the cell count floors to 20, so the nodes run -2052..2052 in steps of 216.
#[test]
fn grid_nodes_are_the_cell_lattice() {
    assert_eq!(cell_count(4500.0, 216.0), 20);
    assert_eq!(closest_grid_cell(-1836.0, 105.0, 4500.0, 216.0), (-1836.0, 108.0));
    assert_eq!(closest_grid_cell(0.0, 0.0, 4500.0, 216.0), (108.0, 108.0));
}

/// Candidate 9934 of `PlaceMonuments` "Harbors" @4500/1337 — the one the recorded score stream
/// rejects. `dx` is 0 and `dz` is exactly -3, so **both** boundary
/// comparisons must be strict `>` for this to reject.
#[test]
fn rejects_the_candidate_the_game_rejected() {
    assert!(!harbor().is_valid_spawn_position(v3(-1836.0, 4.5, 105.0), 4500.0));
}

/// The control. Two of the twenty-three Harbors candidates that reach this gate, both accepted by
/// the game; and candidate 56565, which sits on the `dz = +3` boundary and is saved only by `dx`.
/// A gate that rejects everything passes the test above and fails these.
#[test]
fn accepts_the_candidates_the_game_accepted() {
    let entrance = harbor();
    assert!(entrance.is_valid_spawn_position(v3(-1527.0, 6.0, 1896.0), 4500.0));
    assert!(entrance.is_valid_spawn_position(v3(1884.0, 4.5, 303.0), 4500.0));
    assert!(entrance.is_valid_spawn_position(v3(-1536.0, 4.5, 1839.0), 4500.0));
}

/// `Mathf.Max(gridSize, 1000f)` in `CalculateCellCount`: below 1000 the lattice stops shrinking, so
/// a 1000 and a 500 map share a grid.
#[test]
fn cell_count_floors_the_grid_at_1000() {
    assert_eq!(cell_count(1000.0, 216.0), cell_count(500.0, 216.0));
    assert_eq!(cell_count(1000.0, 216.0), 4);
}

/// `SnapPosition` ceils y and rounds x/z — asserted here because the gate reads its output.
#[test]
fn snap_ceils_y_and_rounds_xz() {
    let snapped = harbor().snap(v3(-1837.4, 4.1, 104.2));
    assert_eq!((snapped.x, snapped.y, snapped.z), (-1836.0, 4.5, 105.0));
}
