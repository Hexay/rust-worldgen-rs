//! Pins the two things a siding's node list depends on beyond the geometry: how many nodes each
//! `SeedRandom.Range` draw advances the cursor, and that the junction set keys on exact bits.

use std::collections::HashSet;

use crate::math::seed;
use crate::stages::rail::common::node_key;
use crate::unity::{round_to_int, v3};

/// `Mathf.RoundToInt` is banker's rounding, so the siding's span bounds are 13 and 20 — a
/// round-half-away-from-zero spelling gives 13 and 20 too, but the branch stage's 53.333332 makes
/// the distinction visible and both stages share the helper.
#[test]
fn range_bounds_round_to_even() {
    assert_eq!(round_to_int(13.333333), 13);
    assert_eq!(round_to_int(20.0), 20);
    assert_eq!(round_to_int(53.333332), 53);
    assert_eq!(round_to_int(0.5), 0);
    assert_eq!(round_to_int(1.5), 2);
}

/// Two draws per candidate, in this order, and the second one is taken even when the candidate is
/// rejected — so a port that short-circuits the first check desynchronises every later draw.
#[test]
fn two_draws_per_candidate_advance_the_same_stream() {
    let mut seed = 1364u32;
    let first = seed::range_i32(&mut seed, 13, 20);
    let second = seed::range_i32(&mut seed, 40, 53);
    assert!((13..20).contains(&first));
    assert!((40..53).contains(&second));

    let mut replay = 1364u32;
    assert_eq!(seed::range_i32(&mut replay, 13, 20), first);
    assert_eq!(seed::range_i32(&mut replay, 40, 53), second);
    assert_eq!(replay, seed);
}

/// `HashSet<Vector3>` keys on `Vector3.Equals(Vector3)`, which is exact component equality — not
/// the approximate `operator ==`. Two nodes an ulp apart are separate junctions.
#[test]
fn junction_keys_are_exact_bit_patterns() {
    let mut set = HashSet::new();
    set.insert(node_key(v3(1.0, 2.0, 3.0)));
    assert!(set.contains(&node_key(v3(1.0, 2.0, 3.0))));
    assert!(!set.contains(&node_key(v3(1.0000001, 2.0, 3.0))));
    // `0f == -0f` is true, but their `GetHashCode`s are 0 and int.MinValue, so the real HashSet
    // never puts them in the same bucket and never compares them. Bit patterns agree with that.
    assert_ne!(node_key(v3(0.0, 0.0, 0.0)), node_key(v3(-0.0, 0.0, 0.0)));
}
