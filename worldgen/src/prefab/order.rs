//! The order `PlaceMonuments` walks its prefabs in — `ArrayEx.Shuffle`, then `ArrayEx.BubbleSort`.
//!
//! Order is not cosmetic. Each prefab's attempt loop scores against the monuments the *earlier*
//! prefabs in this group already placed, so a different order is a different `GetDistanceInfo` and
//! a different acceptance for every prefab after the first. A single-prefab folder hides all of it.
//!
//! ```csharp
//! foreach (string text in array2)
//!     if (!text.Contains("underwater_lab") || World.Config.UnderwaterLabs)
//!     {
//!         Prefab<MonumentInfo>[] array3 = Prefab.Load<MonumentInfo>(text);
//!         array3.Shuffle(ref seed);
//!         list.AddRange(array3);
//!     }
//! Prefab<MonumentInfo>[] array4 = list.ToArray();
//! array4.BubbleSort();
//! ```
//!
//! Shuffled **per folder** and sorted **once over the concatenation**, so a two-folder stage does
//! not interleave its draws.
//!
//! All integer, so no precision regime applies — but see [`Rank`] for the fallback asymmetry that
//! does bite.

use crate::math::seed;

/// The two fields `Prefab.PriorityCompare` reads.
///
/// `priority` is **not** the `num4` that feeds the score. The score reads
/// `Parameters ? Priority + 1 : PrefabPriority.Low`, this reads
/// `Parameters ? Priority : PrefabPriority.Default` — a different fallback *and* no `+ 1`. A prefab
/// with no `Parameters` therefore scores as 1 and sorts as 2, and `monuments.json`'s `priority`
/// field alone cannot tell that case apart from `Priority == Lowest`. Hence `priorityRaw` and
/// `hasParameters` in the dump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rank {
    pub(crate) priority: i32,
    /// Mutable game state, read at the moment `BubbleSort` runs — captured, never derived.
    pub(crate) spawned_count: i32,
}

/// `PrefabPriority.Default`, the fallback when a prefab has no `PrefabParameters`.
#[cfg(test)]
pub(crate) const DEFAULT_PRIORITY: i32 = 2;

fn priority_compare(this: Rank, that: Rank) -> i32 {
    if this.priority == that.priority {
        if this.spawned_count == that.spawned_count {
            return 0;
        }
        return if this.spawned_count >= that.spawned_count { -1 } else { 1 };
    }
    if this.priority <= that.priority {
        -1
    } else {
        1
    }
}

/// `Prefab.CompareTo` — note it forwards to `that.PriorityCompare(this)`, so the receiver is
/// **swapped**. The net effect is a *descending* sort by priority but an *ascending* one by the
/// `SpawnedCount` tiebreak: the two branches read `<=` and `>=` against the same swapped receiver.
/// (`that == null` returns 1; array elements are never null here.)
pub(crate) fn compare_to(this: Rank, that: Rank) -> i32 {
    priority_compare(that, this)
}

/// `ArrayEx.Shuffle` — `Length` iterations of "draw two indices and swap", not Fisher-Yates. It can
/// swap an element with itself and can revisit a pair, so it is not a uniform permutation; that is
/// the point, since the port has to reproduce the biased one exactly.
pub(crate) fn shuffle<T>(array: &mut [T], seed: &mut u32) {
    let len = array.len() as i32;
    for _ in 0..array.len() {
        let a = seed::range_i32(seed, 0, len) as usize;
        let b = seed::range_i32(seed, 0, len) as usize;
        array.swap(a, b);
    }
}

/// `ArrayEx.BubbleSort` — an insertion sort despite the name, and stable on a `CompareTo` of 0
/// because the inner loop breaks on `>= 0`. That stability is what preserves the shuffle within a
/// folder whose prefabs all rank equal.
///
/// Returns whether anything moved. `PlaceCliffsUniform` calls this per site but the ranks only
/// change on a placement, so a caller that tracks its own keys can skip the call outright — on an
/// already-ordered array this performs no writes and is unobservable.
pub(crate) fn bubble_sort<T: Copy>(array: &mut [T], rank: impl Fn(&T) -> Rank) -> bool {
    let mut moved = false;
    for i in 1..array.len() {
        let val = array[i];
        for num in (0..i).rev() {
            let val2 = array[num];
            if compare_to(rank(&val), rank(&val2)) >= 0 {
                break;
            }
            array[num + 1] = val2;
            array[num] = val;
            moved = true;
        }
    }
    moved
}

/// The whole pipeline: shuffle each folder's own array, concatenate in folder order, sort once.
/// `folders` is already `Prefab.Load` order per folder, with any `underwater_lab` entry dropped by
/// the caller.
pub fn arrange<T: Copy>(folders: &mut [Vec<T>], seed: &mut u32, rank: impl Fn(&T) -> Rank) -> Vec<T> {
    let mut all = Vec::new();
    for folder in folders.iter_mut() {
        shuffle(folder, seed);
        all.extend_from_slice(folder);
    }
    bubble_sort(&mut all, rank);
    all
}

#[cfg(test)]
mod tests;
