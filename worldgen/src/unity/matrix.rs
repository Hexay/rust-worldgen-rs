//! `UnityEngine.Matrix4x4`, as much of it as `TerrainPlacementEx` needs.
//!
//! ```csharp
//! Matrix4x4 localToWorld = Matrix4x4.TRS(pos2, q, scale);
//! Matrix4x4 inverse      = localToWorld.inverse;
//! ```
//!
//! # Sources
//!
//! | member | regime | source |
//! |---|---|---|
//! | `MultiplyPoint3x4` | **Mono managed** | the C# below; one narrowing per component |
//! | `TRS` | **native C++** | `MatrixScripting::SetTRS` `0x1805731a0` + `QuaternionToMatrix` `0x1805863c0` |
//! | `inverse` | **native C++** | `MatrixScripting::Inverse` `0x180572520` |
//!
//! Addresses via docs/spec/NATIVE-READING.md's recipe against `UnityPlayer.dll`: name strings at file
//! `0x1cb2340`/`0x1cb2428`, name array `0x1cd4590` (3972 entries), function array `0x1ccc970`,
//! indices 2382 and 2385. Index 2391 is `Internal_CompareApproximately`, the same index that
//! document recorded for build 286 — the table has not moved.
//!
//! **Neither native function contracts anything.** 74 `mulss`, 62 `subss`, 10 `divss` in `Inverse`,
//! legacy SSE scalar with no VEX encoding anywhere; `SetTRS` and `QuaternionToMatrix` likewise. So
//! nothing here may be spelled `mul_add`, and the erosion precedent — `fma_flux` free, `fma_water`
//! wrong — does not arise: there is no fused site to get right or wrong.
//!
//! `unity/matrix/tests.rs` pins `TRS` and `inverse` bit for bit against the game's captured
//! matrices, negative zeros included. Keep the transcription as it is: the game's inverse is 3-4
//! ulps off the exact transpose even on a pure y-rotation at scale 1, which is why
//! [`Matrix4x4::inverse_wide`] scores *worse* and must stay a reference only.

use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

/// Row-major, as the C# struct names it: `m<row><column>`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Matrix4x4 {
    pub(crate) m: [[f32; 4]; 4],
}

impl Matrix4x4 {
    /// `Matrix4x4.TRS(pos, q, s)` → `MatrixScripting::SetTRS` (`0x1805731a0`): `QuaternionToMatrix`
    /// writes the 3x3, each *column* is then scaled by the matching component of `s`, and the
    /// translation is copied into column 3 as raw dwords.
    ///
    /// `QuaternionToMatrix` (`0x1805863c0`) doubles with `addss x, x` rather than `x * 2.0f` — the
    /// same value either way, both exact — and orders its sums `1 - (zz + yy)`, `wz + xy`,
    /// `wy + xz`. Those differ from the spelling below only by commutativity of `+`, which is
    /// bit-identical.
    ///
    /// Native, so f32 throughout with no widening.
    pub(crate) fn trs(pos: Vec3, q: Quat, s: Vec3) -> Self {
        let (x, y, z) = (q.x * 2.0, q.y * 2.0, q.z * 2.0);
        let (xx, yy, zz) = (q.x * x, q.y * y, q.z * z);
        let (xy, xz, yz) = (q.x * y, q.x * z, q.y * z);
        let (wx, wy, wz) = (q.w * x, q.w * y, q.w * z);
        Matrix4x4 {
            m: [
                [(1.0 - (yy + zz)) * s.x, (xy - wz) * s.y, (xz + wy) * s.z, pos.x],
                [(xy + wz) * s.x, (1.0 - (xx + zz)) * s.y, (yz - wx) * s.z, pos.y],
                [(xz - wy) * s.x, (yz + wx) * s.y, (1.0 - (xx + yy)) * s.z, pos.z],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    /// `Matrix4x4.MultiplyPoint3x4`. Managed, so each row evaluates wide and narrows once at the
    /// store into the `Vector3`'s field; the sum associates left to right.
    ///
    /// Measured, not only derived: narrowing every operation instead scores worse.
    pub(crate) fn multiply_point_3x4(&self, point: Vec3) -> Vec3 {
        let row = |r: usize| {
            let m = &self.m[r];
            ((m[0] as f64 * point.x as f64)
                + (m[1] as f64 * point.y as f64)
                + (m[2] as f64 * point.z as f64)
                + m[3] as f64) as f32
        };
        v3(row(0), row(1), row(2))
    }

    /// `Matrix4x4.inverse` → `MatrixScripting::Inverse`, body at `0x180572520`.
    ///
    /// **Gauss-Jordan with partial pivoting on an augmented `[A | I]`** — not an analytic affine
    /// inverse and not a cofactor expansion. Read out of the binary, not guessed; see
    /// docs/spec/NATIVE-READING.md for the recipe.
    ///
    /// The details that a from-memory version gets wrong, each visible in the instruction stream:
    ///
    /// - **Pivoting is by `|a[i][k]|`**, selected with `comiss` + `cmova`/`cmovbe` against the abs
    ///   mask at `0x181f40f40` (`7fffffff` x4). Rows are swapped as pointers; the data never moves.
    ///   The search is a bracket of `3 - k` comparisons — three for column 0, two for column 1, one
    ///   for column 2, none for column 3 — which is the `k + 1..4` scan below.
    ///
    ///   **The tie-break is not uniform, and the port's is not identical to it.** Column 0's bracket
    ///   gives every tie to the lower row index, which is exactly `>` against a running best. From
    ///   column 1 the native compares a running winner held in a register against the next row with
    ///   `cmovbe`, so there a tie goes to the *later* candidate. Reproducing that faithfully means
    ///   tracking the native's register arrangement rather than a permutation, and it buys nothing:
    ///   **no tie ever decides a pivot for a matrix `TRS` can produce** (measured), though the pivot
    ///   order is genuinely non-trivial. The simple rule is kept, with the deviation recorded here
    ///   rather than implemented.
    /// - **The elimination factor is a `divss`** — `f = a[i][k] / a[p][k]` once per row — and the
    ///   elimination itself is `mulss` then `subss` per element, in that order.
    /// - **The final scaling is a reciprocal multiply**, not a divide: `1.0f` (`0x181f3e7b4`) is
    ///   loaded, `divss`'d by the pivot once, and multiplied in. Two different codings of "divide
    ///   by the pivot" inside one function, exactly as `Slerp` and `OrthoNormalVectorFast` differ.
    /// - **A zero pivot is tested for exactly** (`ucomiss` against `xorps`-zero), and yields an
    ///   all-zero matrix rather than an error.
    /// - **No FMA and no VEX anywhere**: 74 `mulss`, 62 `subss`, 10 `divss`, legacy SSE scalar
    ///   throughout. Nothing here contracts, so nothing here may be spelled `mul_add`.
    ///
    /// Native, so f32 throughout with no widening.
    pub(crate) fn inverse(&self) -> Self {
        // `[A | I]`, four rows of eight. The native code builds exactly this on the stack at
        // `rbp-0x79` and strides 0x20.
        let mut rows = [[0.0f32; 8]; 4];
        for (i, row) in rows.iter_mut().enumerate() {
            row[..4].copy_from_slice(&self.m[i]);
            row[4 + i] = 1.0;
        }
        // Which workspace row is currently serving as row k. Swapped instead of the data.
        let mut order = [0usize, 1, 2, 3];

        for k in 0..4 {
            let mut best = k;
            for i in k + 1..4 {
                if rows[order[i]][k].abs() > rows[order[best]][k].abs() {
                    best = i;
                }
            }
            order.swap(k, best);
            let pivot = order[k];
            if rows[pivot][k] == 0.0 {
                return Matrix4x4 { m: [[0.0; 4]; 4] };
            }
            let pivot_row = rows[pivot];
            for &target in &order[k + 1..] {
                let factor = rows[target][k] / pivot_row[k];
                for (j, &value) in pivot_row.iter().enumerate().skip(k + 1) {
                    // The identity half is mostly zero and the native code branches around it.
                    // Equivalent for finite values, kept because it is what the code does.
                    if j >= 4 && value == 0.0 {
                        continue;
                    }
                    rows[target][j] -= value * factor;
                }
            }
        }

        // The Jordan sweep, on the identity half alone — the matrix half is already known — with
        // the reciprocal scaling folded into each row's last subtraction.
        //
        // **The accumulation runs descending**: row 0 subtracts row 3, then row 2, then row 1, and
        // only then multiplies by `1/row0[0]`. Ascending is the natural way to write it and is a
        // different rounding. The interleave in the binary is column-wise — for `k` from 3 down, every row above `k`
        // subtracts row `k`, targets descending — and a row is scaled the moment it takes its last
        // subtraction, which is the same arithmetic as scaling once at the end.
        //
        // Row 3 is scaled with a packed `mulps` over its four identity entries rather than four
        // `mulss`; SIMD lanes round independently, so that is the same value.
        let mut out = [[0.0f32; 4]; 4];
        for k in (0..4).rev() {
            let row = order[k];
            let inverse_pivot = 1.0 / rows[row][k];
            for j in 0..4 {
                let mut value = rows[row][4 + j];
                for above in (k + 1..4).rev() {
                    // `out[above]` is already reduced and scaled; the coefficient comes from this
                    // row's matrix half, which the sweep never touches.
                    value -= rows[row][above] * out[above][j];
                }
                out[k][j] = value * inverse_pivot;
            }
        }
        Matrix4x4 { m: out }
    }

    /// The same elimination carried in `f64` and rounded once per entry — the *accuracy reference*
    /// for [`Self::inverse`], not a model of anything the game runs.
    ///
    /// It exists to ask one question: when the port and the game disagree on a sampled uv, is the
    /// port's transcription the less accurate of the two? Score `PlaceMonuments "Mountains"` on
    /// `traces/mountain-1337-5000` with each and compare. See `stages/monument_terrain.rs`.
    pub(crate) fn inverse_wide(&self) -> Self {
        let mut rows = [[0.0f64; 8]; 4];
        for (i, row) in rows.iter_mut().enumerate() {
            for j in 0..4 {
                row[j] = self.m[i][j] as f64;
            }
            row[4 + i] = 1.0;
        }
        for k in 0..4 {
            let best = (k..4).max_by(|&a, &b| {
                rows[a][k].abs().partial_cmp(&rows[b][k].abs()).unwrap()
            });
            rows.swap(k, best.unwrap());
            let pivot = rows[k];
            for i in 0..4 {
                if i == k {
                    continue;
                }
                let factor = rows[i][k] / pivot[k];
                for j in 0..8 {
                    rows[i][j] -= pivot[j] * factor;
                }
            }
        }
        let mut out = [[0.0f32; 4]; 4];
        for k in 0..4 {
            for j in 0..4 {
                out[k][j] = (rows[k][4 + j] / rows[k][k]) as f32;
            }
        }
        Matrix4x4 { m: out }
    }
}

/// `Transform.position`, `.rotation` and `.lossyScale` as Unity reads them back off a world matrix.
///
/// Column magnitudes and an orthonormalised rotation — measured to reproduce the game's own values,
/// including the `1.00000012` a composed identity scale lands on. Not an approximation of a
/// Unity-private routine; the imprecision is the arithmetic.
pub(crate) fn decompose(m: &Matrix4x4) -> (Vec3, Quat, Vec3) {
    let position = v3(m.m[0][3], m.m[1][3], m.m[2][3]);
    let col = |c: usize| v3(m.m[0][c], m.m[1][c], m.m[2][c]);
    let len = |v: Vec3| (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
    let (sx, sy, sz) = (len(col(0)), len(col(1)), len(col(2)));

    // The rotation of a zero-scaled axis is undefined; the game never authors one, so treat it as
    // identity rather than dividing by zero and producing NaNs that compare equal to nothing.
    let norm = |v: Vec3, s: f32| if s == 0.0 { v } else { v3(v.x / s, v.y / s, v.z / s) };
    let (r0, r1, r2) = (norm(col(0), sx), norm(col(1), sy), norm(col(2), sz));
    let trace = r0.x + r1.y + r2.z;
    let rotation = if trace > 0.0 {
        let w = (trace + 1.0).sqrt() * 0.5;
        let k = 0.25 / w;
        quat((r1.z - r2.y) * k, (r2.x - r0.z) * k, (r0.y - r1.x) * k, w)
    } else if r0.x > r1.y && r0.x > r2.z {
        let x = (1.0 + r0.x - r1.y - r2.z).sqrt() * 0.5;
        let k = 0.25 / x;
        quat(x, (r1.x + r0.y) * k, (r2.x + r0.z) * k, (r1.z - r2.y) * k)
    } else if r1.y > r2.z {
        let y = (1.0 - r0.x + r1.y - r2.z).sqrt() * 0.5;
        let k = 0.25 / y;
        quat((r1.x + r0.y) * k, y, (r2.y + r1.z) * k, (r2.x - r0.z) * k)
    } else {
        let z = (1.0 - r0.x - r1.y + r2.z).sqrt() * 0.5;
        let k = 0.25 / z;
        quat((r2.x + r0.z) * k, (r2.y + r1.z) * k, z, (r0.y - r1.x) * k)
    };
    (position, rotation, v3(sx, sy, sz))
}

/// `a * b`, row-major, the spelling `Matrix4x4.operator*` uses.
pub(crate) fn multiply(a: &Matrix4x4, b: &Matrix4x4) -> Matrix4x4 {
    let mut m = [[0.0f32; 4]; 4];
    for r in 0..4 {
        for c in 0..4 {
            m[r][c] = a.m[r][0] * b.m[0][c]
                + a.m[r][1] * b.m[1][c]
                + a.m[r][2] * b.m[2][c]
                + a.m[r][3] * b.m[3][c];
        }
    }
    Matrix4x4 { m }
}

#[cfg(test)]
mod tests;
