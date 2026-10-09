use super::*;

fn rank(priority: i32, spawned_count: i32) -> Rank {
    Rank { priority, spawned_count }
}

/// The whole reason `arrange` exists: a folder whose prefabs rank equal keeps the shuffle, so the
/// order is decided by the RNG and nothing else.
#[test]
fn bubble_sort_is_stable_when_everything_ranks_equal() {
    let mut array = [0, 1, 2, 3, 4];
    bubble_sort(&mut array, |_| rank(2, 0));
    assert_eq!(array, [0, 1, 2, 3, 4]);
}

/// Descending, despite `CompareTo`'s name — `PriorityCompare` is called on the *other* operand.
#[test]
fn bubble_sort_puts_the_highest_priority_first() {
    let mut array = [(0, 1), (1, 4), (2, 0), (3, 3)];
    bubble_sort(&mut array, |e| rank(e.1, 0));
    assert_eq!(array.map(|e| e.1), [4, 3, 1, 0]);
}

/// Within one priority the tiebreak is `SpawnedCount` — and it runs the *other* way to priority.
/// The two branches of `PriorityCompare` use `<=` and `>=` on the same swapped receiver, so the
/// least-spawned prefab goes first while the highest-priority one does. Pinned because it reads
/// like a bug and the obvious "fix" would reorder every multi-prefab folder.
#[test]
fn equal_priority_falls_back_to_spawned_count_ascending() {
    let mut array = [(0, 1), (1, 7), (2, 3)];
    bubble_sort(&mut array, |e| rank(2, e.1));
    assert_eq!(array.map(|e| e.1), [1, 3, 7]);
}

/// A missing `PrefabParameters` sorts as Default (2) while scoring as Low (1). Two prefabs that
/// both dump `priority: 1` therefore sort differently depending on which case produced it, which is
/// exactly what `priorityRaw`/`hasParameters` exist to disambiguate.
#[test]
fn the_scoring_fallback_and_the_sorting_fallback_disagree() {
    let no_parameters = rank(DEFAULT_PRIORITY, 0);
    let priority_lowest = rank(0, 0);
    assert_ne!(no_parameters, priority_lowest);
    assert!(compare_to(no_parameters, priority_lowest) < 0);
}

/// Two draws per element, always — `replay::check_shuffle` solves for the prefab count from it.
#[test]
fn shuffle_draws_twice_per_element() {
    let mut array = [0u8; 5];
    let mut with = 1337u32;
    shuffle(&mut array, &mut with);

    let mut without = 1337u32;
    for _ in 0..10 {
        seed::range_i32(&mut without, 0, 5);
    }
    assert_eq!(with, without);
}

/// Not Fisher-Yates: an element can be swapped with itself and a pair can be revisited, so some
/// permutations are unreachable and others doubly likely. Pinned so a "cleanup" to the textbook
/// algorithm fails loudly.
#[test]
fn shuffle_is_the_biased_two_draw_swap() {
    let mut seen = std::collections::HashSet::new();
    for seed in 0..2000u32 {
        let mut array = [0, 1, 2];
        let mut state = seed.wrapping_add(1);
        shuffle(&mut array, &mut state);
        seen.insert(array);
    }
    assert_eq!(seen.len(), 6, "all 6 permutations of 3 elements should still be reachable");

    let mut identity = 0usize;
    for seed in 0..2000u32 {
        let mut array = [0, 1, 2];
        let mut state = seed.wrapping_add(1);
        shuffle(&mut array, &mut state);
        identity += usize::from(array == [0, 1, 2]);
    }
    // A uniform shuffle would leave ~1/6 identity; this one leaves noticeably more.
    assert!(identity * 6 > 2000 + 100, "expected the identity bias, got {identity}/2000");
}

#[test]
fn arrange_shuffles_each_folder_separately_then_sorts_the_concatenation() {
    let mut folders = vec![vec![0, 1, 2], vec![3, 4]];
    let mut state = 1337u32;
    let arranged = arrange(&mut folders, &mut state, |_| rank(2, 0));

    let mut expected_state = 1337u32;
    let mut first = [0, 1, 2];
    shuffle(&mut first, &mut expected_state);
    let mut second = [3, 4];
    shuffle(&mut second, &mut expected_state);

    assert_eq!(state, expected_state);
    assert_eq!(arranged, [first.as_slice(), second.as_slice()].concat());
}
