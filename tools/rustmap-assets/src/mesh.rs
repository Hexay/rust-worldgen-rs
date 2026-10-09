//! Mesh (class 43), read from a value tree.
//!
//! A mesh is a byte blob plus a description of how to walk it: `m_Channels` says which
//! attribute lives at which offset in which stream, and the streams are packed one after
//! another with 16-byte alignment between them. Vertex bytes are either inline in
//! `m_VertexData.m_DataSize` or streamed to the `.resS` side-car; indices are always inline.
//!
//! Every mesh carries `m_LocalAABB`, which the decode can be checked against — see the
//! `meshcheck` bin. That box is written by Unity from the same vertices, so agreement is
//! real evidence and not a restatement of the parse.

use crate::object::Value;
use crate::vertex::{
    format_size, read_channels, read_component, stream_starts, stream_strides, CHANNEL_NORMAL,
    CHANNEL_POSITION, CHANNEL_UV0,
};
use std::io::{self, Read, Seek, SeekFrom};

#[derive(Debug, Clone, Copy)]
pub struct SubMesh {
    /// Byte offset into the index buffer, not an index count.
    pub first_byte: u32,
    pub index_count: u32,
    pub base_vertex: u32,
    pub vertex_count: u32,
    /// 0 triangles, 1 quads, 2 lines, 3 line strip, 4 points.
    pub topology: i32,
}

#[derive(Debug, Clone)]
pub struct Mesh {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    /// Whether the source index buffer was 32-bit. Kept because `SubMesh::first_byte` is a
    /// byte offset into that buffer, so turning it into an index needs the original width —
    /// a caller that guesses wrong reads the wrong triangles rather than failing.
    pub wide_indices: bool,
    pub submeshes: Vec<SubMesh>,
    pub centre: [f32; 3],
    pub extent: [f32; 3],
}

/// Where a mesh's vertex bytes live when they are not inline.
pub struct StreamRef {
    pub path: String,
    pub offset: u64,
    pub size: u32,
}

fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

/// The `.resS` reference, or None when the vertex bytes are inline.
pub fn stream_ref(v: &Value) -> Option<StreamRef> {
    let path = v.path("m_StreamData.path").and_then(Value::as_str)?.to_string();
    if path.is_empty() {
        return None;
    }
    Some(StreamRef {
        path,
        offset: v.path("m_StreamData.offset").and_then(Value::as_i64)? as u64,
        size: v.path("m_StreamData.size").and_then(Value::as_i64)? as u32,
    })
}

/// A mesh's vertex bytes, wherever they live: inline in the object, or in the bundle's
/// `.resS` payload. `skew` is the containing file's `SerializedFile::skew` — every node in a
/// bundle sits that far past its stated offset, and reading a streamed mesh without it gives
/// plausible-looking garbage rather than an error.
pub fn vertex_bytes<T: Read + Seek>(
    file: &mut T,
    v: &Value,
    payload: Option<u64>,
    skew: u64,
) -> io::Result<Vec<u8>> {
    let Some(s) = stream_ref(v) else {
        return Ok(v
            .path("m_VertexData.m_DataSize")
            .and_then(Value::as_bytes)
            .map(<[u8]>::to_vec)
            .unwrap_or_default());
    };
    let base = payload.ok_or_else(|| bad("mesh is streamed but the bundle has no .resS"))?;
    let mut b = vec![0u8; s.size as usize];
    file.seek(SeekFrom::Start(base + s.offset + skew))?;
    file.read_exact(&mut b)?;
    Ok(b)
}

/// `vertex_data` is the inline blob or the bytes `stream_ref` points at.
pub fn parse(v: &Value, vertex_data: &[u8]) -> io::Result<Mesh> {
    if v.get("m_MeshCompression").and_then(Value::as_i64).unwrap_or(0) != 0 {
        return Err(bad("mesh is compressed (m_CompressedMesh), which this reader does not decode"));
    }
    let name = v.get("m_Name").and_then(Value::as_str).unwrap_or_default().to_string();
    let count = v.path("m_VertexData.m_VertexCount").and_then(Value::as_i64).unwrap_or(0) as usize;
    let channels = read_channels(v)?;
    let strides = stream_strides(&channels);
    let starts = stream_starts(&strides, count);

    let fetch = |index: usize, dims: usize| -> Vec<[f32; 4]> {
        let Some(c) = channels.get(index).copied().filter(|c| c.dimension >= dims) else {
            return Vec::new();
        };
        (0..count)
            .map(|i| {
                let at = starts[c.stream] + i * strides[c.stream] + c.offset;
                let mut out = [0.0f32; 4];
                for (d, slot) in out.iter_mut().enumerate().take(c.dimension.min(4)) {
                    *slot = read_component(vertex_data, at + d * format_size(c.format), c.format);
                }
                out
            })
            .collect()
    };

    let need = starts.last().copied().unwrap_or(0);
    if count > 0 && vertex_data.len() < need {
        return Err(bad(format!("vertex data is {} bytes, layout needs {need}", vertex_data.len())));
    }

    let positions = fetch(CHANNEL_POSITION, 3).iter().map(|v| [v[0], v[1], v[2]]).collect();
    let normals = fetch(CHANNEL_NORMAL, 3).iter().map(|v| [v[0], v[1], v[2]]).collect();
    let uvs = fetch(CHANNEL_UV0, 2).iter().map(|v| [v[0], v[1]]).collect();

    let wide = v.get("m_IndexFormat").and_then(Value::as_i64).unwrap_or(0) == 1;
    let raw = v.get("m_IndexBuffer").and_then(Value::as_bytes).unwrap_or(&[]);
    let indices = if wide {
        raw.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
    } else {
        raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]) as u32).collect()
    };

    let submeshes = v
        .get("m_SubMeshes")
        .and_then(Value::as_array)
        .unwrap_or(&[])
        .iter()
        .map(|s| {
            let int = |k: &str| s.get(k).and_then(Value::as_i64).unwrap_or(0) as u32;
            SubMesh {
                first_byte: int("firstByte"),
                index_count: int("indexCount"),
                base_vertex: int("baseVertex"),
                vertex_count: int("vertexCount"),
                topology: s.get("topology").and_then(Value::as_i64).unwrap_or(0) as i32,
            }
        })
        .collect();

    Ok(Mesh {
        name,
        positions,
        normals,
        uvs,
        indices,
        wide_indices: wide,
        submeshes,
        centre: vec3(v.path("m_LocalAABB.m_Center")),
        extent: vec3(v.path("m_LocalAABB.m_Extent")),
    })
}

impl Mesh {
    /// Triangle indices of one submesh, already rebased onto this mesh's vertex array.
    ///
    /// Quads are split; lines, strips and points yield nothing, because there is no triangle
    /// in them to draw. Every one of the 76,035 submeshes in `content.bundle` and the 701 in
    /// `assetscenes.bundle` is topology 0 — see the `topocheck` bin — so this is a guard
    /// against a future asset, not a correction to a live bug.
    pub fn triangles(&self, sub: &SubMesh) -> Vec<u32> {
        let stride = if self.wide_indices { 4 } else { 2 };
        let first = sub.first_byte as usize / stride;
        let run = || {
            self.indices.iter().skip(first).take(sub.index_count as usize).map(|i| i + sub.base_vertex)
        };
        match sub.topology {
            0 => run().collect(),
            1 => run()
                .collect::<Vec<_>>()
                .chunks_exact(4)
                .flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]])
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Submeshes this mesh carries that `triangles` cannot draw, for a baker to report.
    pub fn undrawable(&self) -> usize {
        self.submeshes.iter().filter(|s| s.topology > 1).count()
    }

    /// Axis-aligned bounds of the decoded positions, in Unity's centre/extent form.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        let (mut lo, mut hi) = (first, first);
        for p in &self.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        let mut centre = [0.0; 3];
        let mut extent = [0.0; 3];
        for a in 0..3 {
            centre[a] = (lo[a] + hi[a]) * 0.5;
            extent[a] = (hi[a] - lo[a]) * 0.5;
        }
        Some((centre, extent))
    }
}

fn vec3(v: Option<&Value>) -> [f32; 3] {
    let get = |k: &str| v.and_then(|v| v.get(k)).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    [get("x"), get("y"), get("z")]
}

