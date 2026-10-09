use std::cmp::Ordering;

use super::{floor_log2_plus_one, sort_by};

/// The permutation, not just the order: every test compares tagged elements so a stable sort that
/// happens to produce sorted output still fails.
fn tagged(keys: &[i32]) -> Vec<(i32, usize)> {
    keys.iter().copied().zip(0..).collect()
}

fn sorted(keys: &[i32]) -> Vec<(i32, usize)> {
    let mut items = tagged(keys);
    sort_by(&mut items, |a, b| a.0.cmp(&b.0));
    items
}

fn is_sorted(items: &[(i32, usize)]) -> bool {
    items.windows(2).all(|w| w[0].0 <= w[1].0)
}

#[test]
fn floor_log2_plus_one_matches_the_csharp_halving() {
    assert_eq!(floor_log2_plus_one(0), 0);
    assert_eq!(floor_log2_plus_one(1), 1);
    assert_eq!(floor_log2_plus_one(2), 2);
    assert_eq!(floor_log2_plus_one(3), 2);
    assert_eq!(floor_log2_plus_one(16), 5);
    assert_eq!(floor_log2_plus_one(17), 5);
}

#[test]
fn short_inputs_take_the_switch_arms() {
    assert_eq!(sorted(&[]), vec![]);
    assert_eq!(sorted(&[7]), vec![(7, 0)]);
    assert_eq!(sorted(&[2, 1]), vec![(1, 1), (2, 0)]);
    assert_eq!(sorted(&[3, 1, 2]), vec![(1, 1), (2, 2), (3, 0)]);
}

/// 17 elements is the first size past `IntrosortSizeThreshold`, so this is the smallest input that
/// reaches `PickPivotAndPartition` at all.
#[test]
fn sorts_past_the_insertion_threshold() {
    let keys: Vec<i32> = (0..17).map(|i| (i * 7) % 17).collect();
    let out = sorted(&keys);
    assert!(is_sorted(&out));
    assert_eq!(out.len(), 17);
}

#[test]
fn every_element_survives_a_large_shuffle() {
    // A deterministic scramble; the point is size, not randomness.
    let keys: Vec<i32> = (0..500).map(|i: i32| (i * 397 + 11) % 100).collect();
    let out = sorted(&keys);
    assert!(is_sorted(&out));
    let mut tags: Vec<usize> = out.iter().map(|e| e.1).collect();
    tags.sort_unstable();
    assert_eq!(tags, (0..500).collect::<Vec<_>>());
}

/// The property the caller depends on. A stable sort leaves equal keys in input order; .NET's does
/// not, and `GenerateDungeonGrid` shuffles precisely so the sort can break its ties.
#[test]
fn ties_do_not_keep_input_order() {
    let keys = vec![0; 40];
    let mut items = tagged(&keys);
    sort_by(&mut items, |a, b| a.0.cmp(&b.0));
    let tags: Vec<usize> = items.iter().map(|e| e.1).collect();
    assert_ne!(tags, (0..40).collect::<Vec<_>>());
}

/// 20 tie-heavy keys tagged by input index, so this pins the exact permutation and not the
/// multiset. The expected tags were produced by running `List<object>.Sort(Comparison<object>)` on
/// the same input under **.NET 10**, not under the game's Mono mscorlib,
/// which is the honest limit of this check: it is a cross-implementation test of the transcription,
/// valid because at n = 20 both runtimes take the same path — one `PickPivotAndPartition`, then
/// `InsertionSort` on each side — and the two decompiled bodies agree line for line there. The one
/// place they are known to differ, the depth limit, is unreachable at this size.
///
/// The game itself remains the only oracle for the whole algorithm; that check is
/// `GenerateDungeonGrid` @49 at a size with rails.
#[test]
fn reproduces_the_dotnet_permutation() {
    let keys = [5, 3, 5, 1, 9, 3, 7, 1, 5, 9, 2, 8, 6, 4, 4, 2, 7, 8, 6, 3];
    let out = sorted(&keys);
    let tags: Vec<usize> = out.iter().map(|e| e.1).collect();
    assert_eq!(tags, vec![3, 7, 15, 10, 19, 1, 5, 14, 13, 0, 8, 2, 12, 18, 6, 16, 11, 17, 4, 9]);
}

#[test]
fn a_comparator_that_only_reports_equal_leaves_the_input_alone() {
    let mut items = tagged(&[4, 2, 9, 1]);
    sort_by(&mut items, |_, _| Ordering::Equal);
    assert_eq!(items, tagged(&[4, 2, 9, 1]));
}
