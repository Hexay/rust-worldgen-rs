use super::RAD_2_DEG;

/// The tail of [`Vec3::angle`](super::Vec3::angle), on an already-clamped cosine.
pub(super) fn angle_of_cosine(cosine: f32) -> f32 {
    // `(float)Math.Acos(x) * 57.29578f` — the cast binds to the acos, so it narrows first.
    let radians = (cosine as f64).acos() as f32;
    (radians as f64 * RAD_2_DEG as f64) as f32
}

/// The cosine below which [`Vec3::angle`](super::Vec3::angle) exceeds `degrees`: `angle(a, b) > degrees` is exactly
/// `a.angle_cosine(b) == Some(c)` with `c < angle_threshold(degrees)`.
///
/// Sound because `angle` is non-increasing in its cosine — `acos` is decreasing, and both the
/// narrowing to `f32` and the multiply by a positive constant preserve order — so a fixed cutoff on
/// the angle is a fixed cutoff on the cosine. The threshold is not derived in closed form, which
/// would reintroduce exactly the rounding this avoids: it is **bisected for using `angle_of_cosine`
/// itself** over the f32s in `[-1, 1]`, so the boundary it returns is the one that function
/// actually produces. Hoist it out of a loop — the search is ~30 `acos` calls.
///
/// `None` from `angle_cosine` means `angle` returned 0, so the caller compares `0.0 > degrees`
/// rather than consulting this.
pub(crate) fn angle_threshold(degrees: f32) -> f32 {
    // Nothing is steep enough / everything is: the bisection has no bracket in either case.
    if !(angle_of_cosine(-1.0) > degrees) {
        return f32::NEG_INFINITY;
    }
    if angle_of_cosine(1.0) > degrees {
        return f32::INFINITY;
    }
    // f32 in [-1, 1] mapped to a monotone integer, so "the next representable value" is +1 and the
    // bisection terminates on adjacency rather than on a tolerance.
    let (mut lo, mut hi) = (ordered(-1.0), ordered(1.0));
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if angle_of_cosine(from_ordered(mid)) > degrees {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    from_ordered(hi)
}

/// The usual order-preserving `f32` → integer: set the top bit for positives, invert for negatives,
/// so integer `<` on the key agrees with `<` on the float across the sign change.
pub(super) fn ordered(value: f32) -> i64 {
    let bits = value.to_bits();
    let key = if bits & 0x8000_0000 != 0 { !bits } else { bits | 0x8000_0000 };
    key as i64
}

/// The exact inverse of [`ordered`]. A negative float's key has its top bit CLEAR (it was inverted),
/// which is what tells the two branches apart.
pub(super) fn from_ordered(key: i64) -> f32 {
    let key = key as u32;
    f32::from_bits(if key & 0x8000_0000 != 0 { key & 0x7fff_ffff } else { !key })
}
