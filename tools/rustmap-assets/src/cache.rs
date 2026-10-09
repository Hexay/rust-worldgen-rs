//! Opening a bundle: unpack once to a cache file, then read the serialized file from it.
//!
//! Every tool here needs the same three things — the unpacked stream, its object table, and
//! where the `.resS` side-car starts — and unpacking costs tens of seconds and gigabytes, so
//! it happens once per bundle and every later query is a seek.

use crate::serialized::{self, SerializedFile};
use crate::unityfs::Bundle;
use std::fs::File;
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};

pub struct Unpacked {
    pub file: File,
    pub sf: SerializedFile,
    /// Where the `.resS` node starts, before `sf.skew` is added. Streamed textures and mesh
    /// vertices live there; None means the bundle keeps everything inline.
    pub payload: Option<u64>,
}

/// Cache file for a bundle, keyed by its full path and not just its name. Rust ships a
/// `shared/textures.0.bundle` and a `textures/textures.0.bundle` that hold different assets,
/// and the client and the dedicated server each ship a `shared/content.bundle`. Keying on
/// the name alone silently serves one bundle's cache in place of another's.
pub fn path(input: &Path, cache_dir: &Path) -> PathBuf {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let full = std::fs::canonicalize(input)
        .unwrap_or_else(|_| input.to_path_buf())
        .to_string_lossy()
        .to_lowercase();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in full.bytes() {
        hash = (hash ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
    }
    cache_dir.join(format!("{stem}.{hash:08x}.unpacked"))
}

/// One serialized file inside a bundle. Most bundles have exactly one; `assetscenes.bundle`
/// has a scene and a `.sharedAssets` partner for each of its 30 scenes.
pub struct Section {
    /// The node's name, which is what `AssetSceneManifest.json` refers to a scene by.
    pub name: String,
    pub sf: SerializedFile,
}

/// The bundle's first serialized file. Correct for every bundle that has only one; for
/// `assetscenes.bundle` this silently picks one scene out of sixty, so use `open_all` there.
pub fn open(input: &Path, cache_dir: &Path) -> io::Result<Unpacked> {
    let (mut file, payload, nodes) = prepare(input, cache_dir)?;
    let main = nodes
        .first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no serialized file in bundle"))?;
    let sf = serialized::read(&mut file, main.0, main.1)?;
    Ok(Unpacked { file, sf, payload })
}

/// Every serialized file in the bundle. A section that fails to parse is skipped rather than
/// failing the lot — a bundle of sixty is not worth losing to one.
pub fn open_all(input: &Path, cache_dir: &Path) -> io::Result<(File, Vec<Section>, Option<u64>)> {
    let (mut file, payload, nodes) = prepare(input, cache_dir)?;
    let mut sections = Vec::new();
    for (offset, size, name) in nodes {
        match serialized::read(&mut file, offset, size) {
            Ok(sf) => sections.push(Section { name, sf }),
            Err(e) => eprintln!("warning: section {name} did not parse: {e}"),
        }
    }
    Ok((file, sections, payload))
}

/// Unpacks if needed and returns the handle, the `.resS` offset, and every serialized-file
/// node as (offset, size, name).
#[allow(clippy::type_complexity)]
fn prepare(
    input: &Path,
    cache_dir: &Path,
) -> io::Result<(File, Option<u64>, Vec<(u64, u64, String)>)> {
    let cached = path(input, cache_dir);
    let mut bundle = Bundle::open(BufReader::new(File::open(input)?))?;
    if !cached.exists() {
        bundle.extract_to(&cached)?;
    }
    let nodes: Vec<(u64, u64, String)> = bundle
        .nodes
        .iter()
        .filter(|n| !n.name.ends_with(".resS") && !n.name.ends_with(".resource"))
        .map(|n| (n.offset, n.size, n.name.clone()))
        .collect();
    let payload = bundle.nodes.iter().find(|n| n.name.ends_with(".resS")).map(|n| n.offset);
    Ok((File::open(&cached)?, payload, nodes))
}
