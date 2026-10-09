//! A comparison that never reports a difference is a walk that passes while testing nothing. The
//! record filter's half of this lives with it in `pipeline::schedule`.

use super::score::differs;

#[test]
fn identical_layers_do_not_differ() {
    assert!(differs(&[1, 2, 3, 4], &[1, 2, 3, 4], 2).is_none());
}

#[test]
fn a_changed_element_is_reported_once_not_twice() {
    // One wrong i16 is one cell. Counting bytes would call this two.
    let found = differs(&[1, 2, 9, 9], &[1, 2, 3, 4], 2).expect("must report a difference");
    assert!(found.contains("1 cells"), "{found}");
    assert!(found.contains("first at 1"), "{found}");
}

#[test]
fn a_length_change_is_reported_as_length() {
    let found = differs(&[1, 2], &[1, 2, 3, 4], 2).expect("must report a difference");
    assert!(found.contains("length 2 vs 4"), "{found}");
}
