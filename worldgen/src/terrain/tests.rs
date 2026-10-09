use super::*;

/// Every value here is read from `traces/25675327-1000-12345/terrain.json`.
#[test]
fn size_1000_matches_the_fixture() {
    let terrain = Terrain::new(1000, POSITION_Y);
    assert_eq!(terrain.height_res, 1025);
    assert_eq!(terrain.splat_res, 512);
    assert_eq!(terrain.position.x, -500.0);
    assert_eq!(terrain.position.y, -500.0);
    assert_eq!(terrain.one_over_size_x(), 0.001);
}

#[test]
fn height_res_rounds_to_the_closest_power_of_two_not_the_next() {
    assert_eq!(height_res(4500), 4097);
    assert_eq!(height_res(4000), 4097);
    assert_eq!(height_res(3000), 2049);
}

#[test]
fn resolutions_are_capped() {
    assert_eq!(height_res(6000), 4097);
    assert_eq!(splat_res(6000), 2048);
}
