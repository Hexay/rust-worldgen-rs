use super::*;

/// The two literals the game spells as decimals. `1572864` is the dilation source mask
/// (`Rail | Railside`) and `1048576` is the bit `MarkRailside` sets.
#[test]
fn masks_match_the_game_literals() {
    assert_eq!(RAIL | RAILSIDE, 1572864);
    assert_eq!(RAILSIDE, 1048576);
    assert_eq!(RAIL, 524288);
}

/// Road and rail must not share a bit, or one stage's dilation would feed off the other's output.
#[test]
fn rail_bits_are_disjoint_from_road() {
    use crate::stages::road::topology::{ROAD, ROADSIDE};
    assert_eq!((RAIL | RAILSIDE) & (ROAD | ROADSIDE), 0);
}
