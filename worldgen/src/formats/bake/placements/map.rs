//! One decoded map, and `TextureData`'s accessors over it.
//!
//! `TextureData` is a `Color32[]` plus five readers, and `Monument`/`Mountain` use nothing else —
//! no sampler, no GPU path. These run under Mono, so `Mathf.Lerp` widens to double inside and
//! narrows once at the return; that is [`crate::unity::lerp`] and not an f32 chain.

use super::Kind;
use crate::unity::{clamp_int, lerp, round_to_int};

pub struct Map {
    pub width: i32,
    pub height: i32,
    pub kind: Kind,
    data: Vec<u8>,
}

impl Map {
    /// Public so a consumer can hand-build a map for a test without writing an artefact to disk;
    /// the bake itself always arrives through [`super::Bake::load`].
    pub(crate) fn new(width: i32, height: i32, kind: Kind, data: Vec<u8>) -> Map {
        Map { width, height, kind, data }
    }

    /// `TextureData.GetColor` — the texel as `GetPixels32` would hand it over. Channels the bake
    /// dropped read back as zero, which is sound because the accessor that dropped them is the only
    /// one this map is ever read through.
    pub(crate) fn colour(&self, x: i32, y: i32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * self.kind.stride();
        match self.kind {
            Kind::Short => [self.data[i], 0, self.data[i + 1], 0],
            Kind::Int | Kind::Vector => {
                [self.data[i], self.data[i + 1], self.data[i + 2], self.data[i + 3]]
            }
            Kind::Alpha => [0, 0, 0, self.data[i]],
        }
    }

    /// `BitUtility.DecodeShort` — r is the low byte and **b** the high byte; g and a are ignored.
    pub fn get_short(&self, x: i32, y: i32) -> i32 {
        let c = self.colour(x, y);
        i16::from_le_bytes([c[0], c[2]]) as i32
    }

    /// `BitUtility.DecodeInt` — the four channels as a little-endian i32.
    pub fn get_int(&self, x: i32, y: i32) -> i32 {
        i32::from_le_bytes(self.colour(x, y))
    }

    /// `BitUtility.Short2Float` — `(float)b * 3.051944E-05f`, not a division by 32766.
    pub fn get_half(&self, x: i32, y: i32) -> f32 {
        (self.get_short(x, y) as f64 * 3.051944E-05f32 as f64) as f32
    }

    /// `BitUtility.DecodeVector` — `Byte2Float` per channel, which is `* 0.003921569f` and not
    /// `/ 255f`. The two differ in the last bit for most byte values.
    pub(crate) fn get_vector(&self, x: i32, y: i32) -> [f32; 4] {
        self.colour(x, y).map(|b| (b as f64 * 0.003921569f32 as f64) as f32)
    }

    /// The bilinear corner set every interpolating accessor shares: `(int)`-truncate, clamp into
    /// `1..=res-2`, step one, `Min` back to `res-2`, and carry the two fractions.
    ///
    /// The clamp is why the outermost ring of texels is never sampled — a detail that matters when
    /// comparing a port against the game, not a bug to fix.
    fn corners(&self, x: f32, y: f32) -> (i32, i32, i32, i32, f32, f32) {
        let num = (x as f64 * (self.width - 1) as f64) as f32;
        let num2 = (y as f64 * (self.height - 1) as f64) as f32;
        let x0 = clamp_int(num as i32, 1, self.width - 2);
        let y0 = clamp_int(num2 as i32, 1, self.height - 2);
        let x1 = (x0 + 1).min(self.width - 2);
        let y1 = (y0 + 1).min(self.height - 2);
        let tx = (num as f64 - x0 as f64) as f32;
        let ty = (num2 as f64 - y0 as f64) as f32;
        (x0, y0, x1, y1, tx, ty)
    }

    /// `TextureData.GetInterpolatedHalf`.
    pub(crate) fn get_interpolated_half(&self, x: f32, y: f32) -> f32 {
        let (x0, y0, x1, y1, tx, ty) = self.corners(x, y);
        let a = lerp(self.get_half(x0, y0), self.get_half(x1, y0), tx);
        let b = lerp(self.get_half(x0, y1), self.get_half(x1, y1), tx);
        lerp(a, b, ty)
    }

    /// `TextureData.GetInterpolatedInt` — a bitmask cannot be blended, so this rounds to the
    /// nearest texel and reads it whole. `Mathf.RoundToInt` is banker's rounding.
    pub(crate) fn get_interpolated_int(&self, x: f32, y: f32) -> i32 {
        let num = (x as f64 * (self.width - 1) as f64) as f32;
        let num2 = (y as f64 * (self.height - 1) as f64) as f32;
        let x0 = clamp_int(round_to_int(num), 1, self.width - 2);
        let y0 = clamp_int(round_to_int(num2), 1, self.height - 2);
        self.get_int(x0, y0)
    }

    /// `TextureData.GetInterpolatedVector`. `Vector4.Lerp` clamps `t` once and then lerps each
    /// channel, so this is `unity::lerp` four times and not a widened vector op.
    pub fn get_interpolated_vector(&self, x: f32, y: f32) -> [f32; 4] {
        let (x0, y0, x1, y1, tx, ty) = self.corners(x, y);
        let (c00, c10) = (self.get_vector(x0, y0), self.get_vector(x1, y0));
        let (c01, c11) = (self.get_vector(x0, y1), self.get_vector(x1, y1));
        let mut out = [0.0f32; 4];
        for i in 0..4 {
            out[i] = lerp(lerp(c00[i], c10[i], tx), lerp(c01[i], c11[i], tx), ty);
        }
        out
    }

    pub fn texels(&self) -> usize {
        self.width as usize * self.height as usize
    }

    pub fn stored(&self) -> &[u8] {
        &self.data
    }
}
