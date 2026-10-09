use crate::math::seed as rng;

/// The four edge bands, and the `seed % 4` that picks one.
///
/// The switch reads `seed` **before** either draw mutates it, so which band a candidate lands in is
/// decided by the RNG state on entry — reading it after would rotate every band by one attempt.
pub(super) struct Bands {
    pub(super) min: f32,
    pub(super) max: f32,
    pub(super) min2: f32,
    pub(super) max2: f32,
    pub(super) min3: f32,
    pub(super) max3: f32,
    pub(super) min4: f32,
    pub(super) max4: f32,
}

impl Bands {
    pub(super) fn new(terrain: &crate::terrain::Terrain, near: i32, far: i32) -> Bands {
        let (position, size) = (terrain.position, terrain.extent);
        let sub = |a: f32, b: i32| (a as f64 - b as f64) as f32;
        let add = |a: f32, b: f32, c: i32| (a as f64 + b as f64 + c as f64) as f32;
        Bands {
            min: sub(position.x, far),
            max: sub(position.x, near),
            min2: add(position.x, size.x, near),
            max2: add(position.x, size.x, far),
            min3: sub(position.z, far),
            max3: sub(position.z, near),
            min4: add(position.z, size.z, near),
            max4: add(position.z, size.z, far),
        }
    }

    pub(super) fn draw(&self, seed: &mut u32) -> (f32, f32) {
        match *seed % 4 {
            0 => (rng::range_f32(seed, self.min, self.max), rng::range_f32(seed, self.min3, self.max4)),
            1 => (rng::range_f32(seed, self.min2, self.max2), rng::range_f32(seed, self.min3, self.max4)),
            2 => (rng::range_f32(seed, self.min, self.max2), rng::range_f32(seed, self.min3, self.max3)),
            _ => (rng::range_f32(seed, self.min, self.max2), rng::range_f32(seed, self.min4, self.max4)),
        }
    }
}
