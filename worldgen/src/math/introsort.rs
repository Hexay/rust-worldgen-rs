//! `List<T>.Sort(Comparison<T>)` — .NET's introspective sort, transcribed.
//!
//! Rust's `sort_by` is a stable merge sort and `sort_unstable_by` is a pattern-defeating quicksort.
//! Neither produces .NET's permutation, and for this caller the permutation *is* the answer:
//! `GenerateDungeonGrid` shuffles a candidate list and then sorts it on an integer distance, so
//! every tie is broken by the shuffle only because the sort does not preserve input order. A stable
//! sort would silently undo the shuffle and pick a different tunnel entrance.
//!
//! Decompiled from the game's own `mscorlib.dll` (`ArraySortHelper<T>`, build 25129933) rather than
//! from any published reference source — the two disagree on the depth limit, which is
//! `2 * FloorLog2PlusOne(length)` here and `2 * FloorLog2(keys.Length)` in .NET Framework 4.x. The
//! quote below is deliberately untagged: `decomp:rot` only tracks the three game assemblies, so a
//! spec tag naming mscorlib would be a broken tag rather than a check.
//!
//! ```csharp
//! private static void IntroSort(T[] keys, int lo, int hi, int depthLimit, Comparison<T> comparer)
//! {
//!     while (hi > lo)
//!     {
//!         int num = hi - lo + 1;
//!         if (num <= 16)
//!         {
//!             switch (num)
//!             {
//!             case 1: break;
//!             case 2: SwapIfGreater(keys, comparer, lo, hi); break;
//!             case 3:
//!                 SwapIfGreater(keys, comparer, lo, hi - 1);
//!                 SwapIfGreater(keys, comparer, lo, hi);
//!                 SwapIfGreater(keys, comparer, hi - 1, hi);
//!                 break;
//!             default: InsertionSort(keys, lo, hi, comparer); break;
//!             }
//!             break;
//!         }
//!         if (depthLimit == 0) { Heapsort(keys, lo, hi, comparer); break; }
//!         depthLimit--;
//!         int num2 = PickPivotAndPartition(keys, lo, hi, comparer);
//!         IntroSort(keys, num2 + 1, hi, depthLimit, comparer);
//!         hi = num2 - 1;
//!     }
//! }
//! ```

use std::cmp::Ordering;

/// `List<T>.Sort(Comparison<T>)` over the whole list.
pub(crate) fn sort_by<T, F: Fn(&T, &T) -> Ordering>(items: &mut [T], compare: F) {
    if items.len() >= 2 {
        let hi = items.len() - 1;
        let depth = 2 * floor_log2_plus_one(items.len());
        intro_sort(items, 0, hi as isize, depth, &compare);
    }
}

/// `IntrospectiveSortUtilities.FloorLog2PlusOne`: integer halving, so `n = 0` gives 0.
fn floor_log2_plus_one(mut n: usize) -> i32 {
    let mut count = 0;
    while n >= 1 {
        count += 1;
        n /= 2;
    }
    count
}

/// `hi` is signed because `PickPivotAndPartition` can return 0 and the caller then recurses with
/// `hi = -1`; the C# does the same arithmetic in `int`.
fn intro_sort<T, F: Fn(&T, &T) -> Ordering>(
    items: &mut [T],
    lo: isize,
    mut hi: isize,
    mut depth_limit: i32,
    compare: &F,
) {
    while hi > lo {
        let size = hi - lo + 1;
        if size <= 16 {
            match size {
                1 => {}
                2 => swap_if_greater(items, compare, lo, hi),
                3 => {
                    swap_if_greater(items, compare, lo, hi - 1);
                    swap_if_greater(items, compare, lo, hi);
                    swap_if_greater(items, compare, hi - 1, hi);
                }
                _ => insertion_sort(items, lo, hi, compare),
            }
            return;
        }
        if depth_limit == 0 {
            heapsort(items, lo, hi, compare);
            return;
        }
        depth_limit -= 1;
        let pivot = pick_pivot_and_partition(items, lo, hi, compare);
        intro_sort(items, pivot + 1, hi, depth_limit, compare);
        hi = pivot - 1;
    }
}

/// Median of three into `keys[middle]`, the pivot parked at `hi - 1`, then a two-pointer scan whose
/// inner loops have **no bounds test** — they rely on the pivot and the medianed ends as sentinels.
fn pick_pivot_and_partition<T, F: Fn(&T, &T) -> Ordering>(
    items: &mut [T],
    lo: isize,
    hi: isize,
    compare: &F,
) -> isize {
    let middle = lo + (hi - lo) / 2;
    swap_if_greater(items, compare, lo, middle);
    swap_if_greater(items, compare, lo, hi);
    swap_if_greater(items, compare, middle, hi);
    swap(items, middle, hi - 1);
    let pivot = hi - 1;

    let mut left = lo;
    let mut right = hi - 1;
    while left < right {
        loop {
            left += 1;
            if compare(at(items, left), at(items, pivot)) != Ordering::Less {
                break;
            }
        }
        loop {
            right -= 1;
            if compare(at(items, pivot), at(items, right)) != Ordering::Less {
                break;
            }
        }
        if left >= right {
            break;
        }
        swap(items, left, right);
    }
    swap(items, left, hi - 1);
    left
}

fn heapsort<T, F: Fn(&T, &T) -> Ordering>(items: &mut [T], lo: isize, hi: isize, compare: &F) {
    let n = hi - lo + 1;
    for i in (1..=n / 2).rev() {
        down_heap(items, i, n, lo, compare);
    }
    for i in (2..=n).rev() {
        swap(items, lo, lo + i - 1);
        down_heap(items, 1, i - 1, lo, compare);
    }
}

fn down_heap<T, F: Fn(&T, &T) -> Ordering>(
    items: &mut [T],
    mut i: isize,
    n: isize,
    lo: isize,
    compare: &F,
) {
    while i <= n / 2 {
        // The C# holds the descending element in a local and shifts children up into the hole it
        // leaves; swapping it down step by step moves the same elements to the same places without
        // needing `T: Clone`. `held` therefore has to follow it, which is what `lo + i - 1` is
        // after `i = child`.
        let held = lo + i - 1;
        let mut child = 2 * i;
        if child < n
            && compare(at(items, lo + child - 1), at(items, lo + child)) == Ordering::Less
        {
            child += 1;
        }
        if compare(at(items, held), at(items, lo + child - 1)) != Ordering::Less {
            break;
        }
        items.swap(held as usize, (lo + child - 1) as usize);
        i = child;
    }
}

fn insertion_sort<T, F: Fn(&T, &T) -> Ordering>(items: &mut [T], lo: isize, hi: isize, compare: &F) {
    for i in lo..hi {
        let mut j = i;
        while j >= lo && compare(at(items, i + 1), at(items, j)) == Ordering::Less {
            j -= 1;
        }
        // `keys[j+1] = keys[j]` down the run then one store is a rotate of [j+1 ..= i+1].
        items[(j + 1) as usize..=(i + 1) as usize].rotate_right(1);
    }
}

fn swap_if_greater<T, F: Fn(&T, &T) -> Ordering>(items: &mut [T], compare: &F, a: isize, b: isize) {
    if a != b && compare(at(items, a), at(items, b)) == Ordering::Greater {
        swap(items, a, b);
    }
}

fn swap<T>(items: &mut [T], i: isize, j: isize) {
    if i != j {
        items.swap(i as usize, j as usize);
    }
}

fn at<T>(items: &[T], i: isize) -> &T {
    &items[i as usize]
}

#[cfg(test)]
mod tests;
