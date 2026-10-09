//! Port of Rust.Global's `SeedRandom`, plus the two terrain axis angles derived from the world
//! seed. Verified against `traces/*/world.json` (`biomeAxisAngle` 292 at seed 12345, 51 at 1337).

pub(crate) mod jump;

pub(crate) fn xorshift(x: &mut u32) -> u32 {
    *x ^= *x << 13;
    *x ^= *x >> 17;
    *x ^= *x << 5;
    *x
}

pub fn range_i32(seed: &mut u32, min: i32, max: i32) -> i32 {
    let span = (max - min) as u32;
    min + (xorshift(seed) % span) as i32
}

/// `SeedRandom.Xorshift01` — `(float)Xorshift(ref x) * 2.3283064E-10f`. One multiply, so the
/// precision model does not bite here.
pub(crate) fn xorshift01(seed: &mut u32) -> f32 {
    xorshift(seed) as f32 * 2.3283064E-10
}

pub(crate) fn value(seed: &mut u32) -> f32 {
    xorshift01(seed)
}

/// `SeedRandom.Range(ref uint, float, float)` — `min + Xorshift01(ref seed) * (max - min)`. The
/// whole return expression narrows once, and it is two chained operations, so that matters.
pub(crate) fn range_f32(seed: &mut u32, min: f32, max: f32) -> f32 {
    let t = xorshift01(seed) as f64;
    (min as f64 + t * (max as f64 - min as f64)) as f32
}

pub(crate) fn sign(seed: &mut u32) -> i32 {
    if !xorshift(seed).is_multiple_of(2) {
        -1
    } else {
        1
    }
}

/// `(lootAxisAngle, biomeAxisAngle)` — `TerrainMeta.Init`. Consumes three draws in this order;
/// any other order gives a plausible-looking but wrong biome orientation.
pub fn axis_angles(world_seed: u32) -> (f32, f32) {
    let mut seed = world_seed;
    let loot = range_i32(&mut seed, 0, 4) * 90;
    let jitter = range_i32(&mut seed, -45, 46);
    let flip = sign(&mut seed);
    (loot as f32, (loot + jitter + flip * 90) as f32)
}

#[cfg(test)]
mod tests;
