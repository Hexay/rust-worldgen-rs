//! The four base layers, and the byte encoding the game serialises them in.
//!
//! Layout is plane-major (`((plane * res + z) * res + x)`) and little-endian — see
//! `viewer/docs/format.md`, which is the canonical reference for the on-disk format.

use std::fs;
use std::path::Path;

use crate::formats::le;

pub const LAYERS: [&str; 4] = ["height", "biome", "topology", "splat"];

pub struct Maps {
    pub height: Vec<i16>,
    pub biome: Vec<u8>,
    pub topology: Vec<i32>,
    pub splat: Vec<u8>,
}

/// What the four base layers occupy for a terrain of this size. Height is at the height
/// resolution; the other three are at the (much coarser) splat resolution.
pub fn footprint(terrain: &crate::terrain::Terrain) -> Vec<crate::runtime::mem::Alloc> {
    use crate::terrain::{BIOME_CHANNELS, SPLAT_CHANNELS};
    vec![
        crate::runtime::mem::Alloc {
            name: "height",
            bytes: terrain.height_len() * std::mem::size_of::<i16>(),
            note: "i16 at height res — erosion's input",
        },
        crate::runtime::mem::Alloc {
            name: "topology",
            bytes: terrain.splat_len() * std::mem::size_of::<i32>(),
            note: "bitfield at splat res",
        },
        crate::runtime::mem::Alloc {
            name: "splat",
            bytes: terrain.splat_len() * SPLAT_CHANNELS,
            note: "8 channels, u8",
        },
        crate::runtime::mem::Alloc {
            name: "biome",
            bytes: terrain.splat_len() * BIOME_CHANNELS,
            note: "5 channels, u8",
        },
    ]
}

impl Maps {
    pub fn bytes(&self, layer: &str) -> Vec<u8> {
        match layer {
            "height" => self.height.iter().flat_map(|v| v.to_le_bytes()).collect(),
            "biome" => self.biome.clone(),
            "topology" => self.topology.iter().flat_map(|v| v.to_le_bytes()).collect(),
            "splat" => self.splat.clone(),
            other => panic!("unknown layer {other}"),
        }
    }

    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(dir)?;
        for layer in LAYERS {
            let bytes = self.bytes(layer);
            fs::write(dir.join(format!("{layer}.bin")), &bytes)?;
            println!("  {layer}.bin  {} bytes", bytes.len());
        }
        Ok(())
    }
}

pub fn read_i16(path: &Path) -> std::io::Result<Vec<i16>> {
    Ok(le::values(&fs::read(path)?, i16::from_le_bytes).collect())
}

pub fn read_i32(path: &Path) -> std::io::Result<Vec<i32>> {
    Ok(le::values(&fs::read(path)?, i32::from_le_bytes).collect())
}

pub fn to_bytes_i16(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
