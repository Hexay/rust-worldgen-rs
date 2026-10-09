use super::*;
use super::endpoints::power_connects;

/// `Heuristic` with diagonals is Chebyshev, not Manhattan or Euclidean — it is what makes a
/// diagonal step cost the same as an orthogonal one. The heap's quirks are pinned in
/// `frontier::tests`.
#[test]
fn heuristic_is_chebyshev() {
    let finder = PathFinder::new(vec![1; 1], 1);
    assert_eq!(finder.heuristic(Point { x: 0, y: 0 }, Point { x: 3, y: -7 }), 7);
    assert_eq!(
        finder.heuristic_list(Point { x: 0, y: 0 }, &[Point { x: 9, y: 0 }, Point { x: 0, y: 2 }]),
        2
    );
    assert_eq!(finder.heuristic_list(Point { x: 0, y: 0 }, &[]), i32::MAX);
}

/// The grid is `World.Size / 7.5` cells a side, truncated: 133 at size 1000 and 600 at 4500. A
/// rounded 134 would move every node of every power line.
#[test]
fn grid_resolution() {
    assert_eq!((1000.0f32 / 7.5) as i32, 133);
    assert_eq!((4500.0f32 / 7.5) as i32, 600);
}

/// A connect nested below the prefab root has a `$localPosition` relative to that parent, so only
/// `$rootPosition` composes with the monument transform. fishing_village_b's Power connect is the
/// live case: the two differ by 90 degrees about Y, which is four cells of route.
#[test]
fn connects_are_root_relative_and_power_only() {
    let dump = json::parse(
        r#"[
          {"name": "village", "pathConnects": [
            {"Type": "Trail", "$localPosition": {"x": 1.0, "y": 0.0, "z": 0.0},
             "$rootPosition": {"x": 1.0, "y": 0.0, "z": 0.0}},
            {"Type": "Power", "$localPosition": {"x": -64.35, "y": 2.06, "z": -24.61},
             "$rootPosition": {"x": 24.61, "y": 2.06, "z": -64.35}}]},
          {"name": "substation", "pathConnects": []}
        ]"#,
    )
    .unwrap();
    let table = power_connects(&dump).unwrap();
    assert_eq!(table["village"], vec![v3(24.61, 2.06, -64.35)]);
    assert!(table["substation"].is_empty());
}

/// A dump with no `pathConnects` key anywhere is rejected rather than read as "no monument has a
/// Power connect" — that shape produces zero power lines and looks like a legitimate answer.
#[test]
fn a_dump_without_connects_is_rejected() {
    let dump = json::parse(r#"[{"name": "village", "id": 1}]"#).unwrap();
    let why = power_connects(&dump).expect_err("must be rejected");
    assert!(why.contains("carries no pathConnects"), "{why}");
}

/// The two rejections must not share a message: a dump that has `pathConnects` but predates
/// `$rootPosition` sent the reader hunting for a file that carries connects — which this one does.
#[test]
fn connects_without_a_root_position_say_so() {
    let dump = json::parse(
        r#"[{"name": "village", "pathConnects": [
             {"Type": "Power", "$localPosition": {"x": 1.0, "y": 0.0, "z": 0.0}}]}]"#,
    )
    .unwrap();
    let why = power_connects(&dump).expect_err("must be rejected");
    assert!(why.contains("$rootPosition"), "{why}");
}
