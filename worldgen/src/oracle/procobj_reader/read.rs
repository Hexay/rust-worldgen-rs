//! Binary readers for the `procobj-*.bin` capture files.

use super::{Hits, Origins};
#[cfg(test)]
use super::{Level, Scales, Transforms};
use crate::unity::physx::{Collider, Object};
use crate::unity::quat::quat;
#[cfg(test)]
use crate::unity::quat::Quat;
use crate::unity::{v3, Vec3};

pub(crate) fn read_objects(bytes: &[u8]) -> Result<Vec<Object>, String> {
    let mut r = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    while !r.done() {
        let index = r.i32()?;
        let name_len = r.i32()?;
        let name = r.utf8(name_len)?;
        let collider = match r.i32()? {
            0 => Collider::Mesh,
            1 => Collider::Box,
            _ => Collider::Other,
        };
        let position = r.vec3()?;
        let rotation = quat(r.f32()?, r.f32()?, r.f32()?, r.f32()?);
        let scale = r.vec3()?;
        let local_to_world = r.matrix()?;
        let world_to_local = r.matrix()?;
        let bounds = (r.vec3()?, r.vec3()?);
        let vertex_count = r.i32()?;
        let index_count = r.i32()?;
        if vertex_count < 0 || index_count < 0 {
            return Err(format!("object {index}: negative counts, the stream is misaligned"));
        }
        let mut vertices = Vec::with_capacity(vertex_count as usize);
        for _ in 0..vertex_count {
            vertices.push(r.vec3()?);
        }
        let mut indices = Vec::with_capacity(index_count as usize);
        for _ in 0..index_count {
            indices.push(r.i32()? as u32);
        }
        if index_count % 3 != 0 {
            return Err(format!("object {index}: {index_count} indices is not whole triangles"));
        }
        if let Some(bad) = indices.iter().find(|i| **i >= vertex_count as u32) {
            return Err(format!("object {index}: index {bad} past {vertex_count} vertices"));
        }
        out.push(Object {
            index,
            name,
            collider,
            position,
            rotation,
            scale,
            exact_scale: None,
            local_to_world,
            world_to_local,
            bounds,
            // The capture holds only `.min`/`.max`; casts against it take `Origins::height` instead.
            bounds_size: v3(bounds.1.x - bounds.0.x, bounds.1.y - bounds.0.y, bounds.1.z - bounds.0.z),
            vertices,
            indices,
        });
    }
    Ok(out)
}

/// Absent from older captures, so the caller treats `Ok(vec![])` as "not captured"
/// rather than "no objects" — see the `-ProcObj` profile in `scripts/capture/probe-run.ps1`.
#[cfg(test)]
pub(crate) fn read_scales(bytes: &[u8]) -> Result<Vec<Scales>, String> {
    let mut r = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    while !r.done() {
        let index = r.i32()?;
        let depth = r.i32()?;
        if !(1..=64).contains(&depth) {
            return Err(format!("scales {index}: implausible chain depth {depth}"));
        }
        let mut chain = Vec::with_capacity(depth as usize);
        for _ in 0..depth {
            chain.push(r.vec3()?);
        }
        out.push(Scales { index, chain });
    }
    Ok(out)
}

/// Absent from older captures; an empty result means "not captured", and the caller recomputes.
pub(crate) fn read_origins(bytes: &[u8]) -> Result<Vec<Origins>, String> {
    let mut r = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    while !r.done() {
        let index = r.i32()?;
        let x = (r.i32()?, r.i32()?);
        let z = (r.i32()?, r.i32()?);
        if x.1 < x.0 || z.1 < z.0 {
            return Err(format!("origins {index}: empty rectangle {x:?} {z:?}"));
        }
        let (top, height) = (r.f32()?, r.f32()?);
        let mut world_x = Vec::with_capacity((x.1 - x.0 + 1) as usize);
        for _ in x.0..=x.1 {
            world_x.push(r.f32()?);
        }
        let mut world_z = Vec::with_capacity((z.1 - z.0 + 1) as usize);
        for _ in z.0..=z.1 {
            world_z.push(r.f32()?);
        }
        out.push(Origins { index, x, z, top, height, world_x, world_z });
    }
    Ok(out)
}

/// Absent from older captures; an empty result means "not captured", as with [`read_scales`].
#[cfg(test)]
pub(crate) fn read_transforms(bytes: &[u8]) -> Result<Vec<Transforms>, String> {
    let mut r = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    while !r.done() {
        let index = r.i32()?;
        let depth = r.i32()?;
        if !(1..=64).contains(&depth) {
            return Err(format!("transforms {index}: implausible chain depth {depth}"));
        }
        let mut chain = Vec::with_capacity(depth as usize);
        for _ in 0..depth {
            chain.push(Level {
                local_position: r.vec3()?,
                local_rotation: r.quat()?,
                local_scale: r.vec3()?,
                local_to_world: r.matrix()?,
            });
        }
        out.push(Transforms {
            index,
            chain,
            position: r.vec3()?,
            rotation: r.quat()?,
            matrix_position: r.vec3()?,
            matrix_rotation: r.quat()?,
            matrix_lossy_scale: r.vec3()?,
        });
    }
    Ok(out)
}

pub(crate) fn read_hits(bytes: &[u8]) -> Result<Vec<Hits>, String> {
    let mut r = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    while !r.done() {
        let index = r.i32()?;
        let x = (r.i32()?, r.i32()?);
        let z = (r.i32()?, r.i32()?);
        if x.1 < x.0 || z.1 < z.0 {
            return Err(format!("hits {index}: empty rectangle {x:?} {z:?}"));
        }
        let mut hits = Hits { index, x, z, cells: Vec::new() };
        let count = hits.expected_cells();
        hits.cells.reserve(count);
        for _ in 0..count {
            let hit = r.u8()?;
            let y = r.f32()?;
            hits.cells.push((hit != 0).then_some(y));
        }
        out.push(hits);
    }
    Ok(out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).ok_or("length overflow")?;
        let slice = self.bytes.get(self.at..end).ok_or_else(|| {
            format!("wanted {n} bytes at {} but the file has {}", self.at, self.bytes.len())
        })?;
        self.at = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn vec3(&mut self) -> Result<Vec3, String> {
        Ok(v3(self.f32()?, self.f32()?, self.f32()?))
    }

    #[cfg(test)]
    fn quat(&mut self) -> Result<Quat, String> {
        Ok(quat(self.f32()?, self.f32()?, self.f32()?, self.f32()?))
    }

    /// Row-major, row varying slowest — the probe's `Matrix` writer.
    fn matrix(&mut self) -> Result<[[f32; 4]; 4], String> {
        let mut m = [[0.0f32; 4]; 4];
        for row in m.iter_mut() {
            for cell in row.iter_mut() {
                *cell = self.f32()?;
            }
        }
        Ok(m)
    }

    fn utf8(&mut self, len: i32) -> Result<String, String> {
        if len < 0 {
            return Err("negative name length, the stream is misaligned".into());
        }
        String::from_utf8(self.take(len as usize)?.to_vec()).map_err(|e| e.to_string())
    }
}
