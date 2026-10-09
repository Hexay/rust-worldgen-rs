//! Texture2D and Texture2DArray, read through the type tree.
//!
//! This used to derive the layout by hand and locate `m_StreamData` by searching for a
//! record whose size matched the image. That worked, but only after the discovery that the
//! field run before it is not a fixed length — the first version parsed 391 of 2595 headers
//! and failed quietly. `object::read` gets the layout from the file itself, so there is
//! nothing left to guess.

use crate::object::Value;
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Dxt1,
    Dxt5,
    Bc4,
    Bc5,
    Bc6h,
    Bc7,
    /// Crunch-compressed variants. These are a second compression layer on top of the
    /// block format and need a crunch decoder before the blocks even exist.
    Dxt1Crunched,
    Dxt5Crunched,
    Bc4Crunched,
    Bc5Crunched,
    Rgba32,
    Rgb24,
    Alpha8,
    Other(i32),
}

impl Format {
    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Format::Alpha8,
            3 => Format::Rgb24,
            4 => Format::Rgba32,
            10 => Format::Dxt1,
            12 => Format::Dxt5,
            26 => Format::Bc4,
            27 => Format::Bc5,
            24 => Format::Bc6h,
            25 => Format::Bc7,
            28 => Format::Dxt1Crunched,
            29 => Format::Dxt5Crunched,
            64 => Format::Bc4Crunched,
            65 => Format::Bc5Crunched,
            other => Format::Other(other),
        }
    }

    pub fn is_crunched(self) -> bool {
        matches!(
            self,
            Format::Dxt1Crunched | Format::Dxt5Crunched | Format::Bc4Crunched | Format::Bc5Crunched
        )
    }

    pub fn label(self) -> String {
        match self {
            Format::Other(id) => format!("format{id}"),
            other => format!("{other:?}"),
        }
    }
}

#[derive(Debug)]
pub struct Texture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// Slice count. 1 for a plain Texture2D.
    pub depth: u32,
    pub format: Format,
    pub mip_count: u32,
    /// Where the pixels live. Empty path means they are inline after the header.
    pub stream_path: String,
    pub stream_offset: u64,
    pub stream_size: u32,
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}

impl Texture {
    /// A Texture2D or Texture2DArray already read into a value tree.
    ///
    /// A Texture2DArray reports its pixel format as a GraphicsFormat rather than a
    /// TextureFormat, and the two enums do not agree — callers that need to decode an array
    /// should not trust `format`. See `terraintex`, which settles it by measurement.
    pub fn from_value(v: &Value) -> io::Result<Texture> {
        let int = |k: &str| v.get(k).and_then(Value::as_i64);
        let width = int("m_Width").ok_or_else(|| bad("no m_Width"))? as u32;
        let height = int("m_Height").ok_or_else(|| bad("no m_Height"))? as u32;
        Ok(Texture {
            name: v.get("m_Name").and_then(Value::as_str).unwrap_or_default().to_string(),
            width,
            height,
            depth: int("m_Depth").unwrap_or(1).max(1) as u32,
            format: Format::from_id(int("m_TextureFormat").or_else(|| int("m_Format")).unwrap_or(0) as i32),
            mip_count: int("m_MipCount").unwrap_or(1) as u32,
            stream_path: v
                .path("m_StreamData.path")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            stream_offset: v.path("m_StreamData.offset").and_then(Value::as_i64).unwrap_or(0) as u64,
            stream_size: v.path("m_StreamData.size").and_then(Value::as_i64).unwrap_or(0) as u32,
        })
    }
}
