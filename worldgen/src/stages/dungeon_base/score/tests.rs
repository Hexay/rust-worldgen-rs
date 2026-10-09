use super::{report, Actual};
use crate::unity::quat::quat;
use crate::stagekit::dungeon::base_dump::DumpedSegment;
use crate::unity::v3;

fn pair(x: f32, prefab: Option<u32>) -> (Actual, DumpedSegment) {
    (
        Actual {
            position: v3(x, 1.0, 2.0),
            rotation: quat(0.0, 0.0, 0.0, 1.0),
            prefab_id: prefab,
            link_id: Some(7),
            score: 1,
            cost: 2,
            floor: 0,
        },
        DumpedSegment {
            position: v3(x, 1.0, 2.0),
            rotation: quat(0.0, 0.0, 0.0, 1.0),
            prefab_id: prefab,
            link_id: Some(7),
            score: 1,
            cost: 2,
            floor: 0,
        },
    )
}

#[test]
fn an_identical_list_is_exact_and_counts_the_start_segments() {
    let (mut ours, mut game) = (Vec::new(), Vec::new());
    for (a, b) in [pair(0.0, None), pair(1.0, Some(10)), pair(2.0, Some(11))] {
        ours.push(a);
        game.push(b);
    }
    let summary = report(&ours, &game, true);
    assert!(summary.is_exact());
    assert_eq!(summary.total, 3);
    assert_eq!(summary.matched, 3);
    // The prefab == null entrance start segment is scored, not skipped.
    assert_eq!(summary.starts, 1);
}

/// One ulp on a position is a failure. These come out of `FromToRotation` and a socket transform —
/// there is no sampling noise to tolerate, so a near-match is a transcription error.
#[test]
fn one_ulp_of_position_is_a_failure() {
    let (mut ours, game) = (Vec::new(), vec![pair(5.0, Some(10)).1]);
    let mut a = pair(5.0, Some(10)).0;
    a.position.x = f32::from_bits(5.0f32.to_bits() + 1);
    ours.push(a);

    let summary = report(&ours, &game, true);
    assert!(!summary.is_exact());
    assert_eq!(summary.matched, 0);
    assert!(summary.failures[0].contains("position"), "{:?}", summary.failures);
    assert!(!summary.only_zero_signs, "a real ulp must not be excused as a zero sign");
}

/// Two segments placed from one prefab share one `DungeonBaseLink`, and the count limits compare by
/// reference — so the same prefab under a different link identity is a different run.
#[test]
fn a_link_identity_mismatch_is_a_failure() {
    let (mut a, b) = pair(5.0, Some(10));
    a.link_id = Some(8);
    let summary = report(&[a], &[b], true);
    assert!(!summary.is_exact());
    assert!(summary.failures[0].contains("link"), "{:?}", summary.failures);
}

/// The same mismatch is **not** scored when the two dumps came from different runs. A `linkId` is a
/// Unity instance id, so across processes it is untranslatable rather than wrong. The rest of the
/// comparison must survive: this must not become a way to pass.
#[test]
fn a_link_mismatch_is_not_scored_across_two_captures_but_the_rest_still_is() {
    let (mut a, b) = pair(5.0, Some(10));
    a.link_id = Some(8);
    assert!(report(&[a], &[b], false).is_exact());

    let (mut c, d) = pair(5.0, Some(10));
    c.link_id = Some(8);
    c.prefab_id = Some(11);
    let summary = report(&[c], &[d], false);
    assert!(!summary.is_exact(), "a wrong prefab must still fail with links uncomparable");
    assert!(summary.failures[0].contains("prefab"), "{:?}", summary.failures);
}

/// `-0.0` is a miss, and it says why. The probe's JSON writer drops the sign of a zero, so this is
/// the one difference the capture cannot arbitrate — but "cannot arbitrate" is not "equal", and
/// scoring it as a pass is the `==` equality BIT-EXACT-METHOD §3 exists to forbid.
#[test]
fn a_negative_zero_is_a_miss_and_is_labelled_as_unarbitrable() {
    let (mut a, b) = pair(5.0, Some(10));
    a.rotation.z = -0.0;
    let summary = report(&[a], &[b], true);
    assert!(!summary.is_exact());
    assert_eq!(summary.matched, 0, "-0.0 must not score as 0.0");
    assert!(summary.failures[0].contains("sign of zero only"), "{:?}", summary.failures);
    // The caller degrades on this so the sweep stops reading an unarbitrable row as a port defect.
    assert!(summary.only_zero_signs);

    // And a real difference must NOT pick up the note.
    let (mut c, d) = pair(5.0, Some(10));
    c.rotation.z = f32::from_bits(0.25f32.to_bits() + 1);
    let other = report(&[c], &[d], true);
    assert!(!other.failures[0].contains("sign of zero"), "{:?}", other.failures);
    assert!(!other.only_zero_signs);
}

/// A short list must not read as a pass on its prefix — the count is checked separately from the
/// per-index compare, so truncation cannot hide behind "everything I compared matched".
#[test]
fn a_truncated_list_fails_on_the_count_even_when_every_pair_matches() {
    let (a, b) = pair(0.0, Some(10));
    let (_, b2) = pair(1.0, Some(11));
    let summary = report(&[a], &[b, b2], true);
    assert!(!summary.is_exact());
    assert_eq!(summary.matched, 1, "the one comparable pair does match");
    assert!(summary.failures[0].contains("segment count"), "{:?}", summary.failures);
    assert!(!summary.only_zero_signs, "a truncation is not an unarbitrable sign");
}
