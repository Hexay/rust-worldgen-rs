//! Producer for the `TerrainPlacement` texture bake. See docs/guides/PLACEMENT-BAKE.md.
//!
//! usage: placementbake <monuments.bundle> <guids.tsv> [--write out.bin]
//!
//! Decodes each demanded texture's mip 0 into the form `TextureData`'s accessors read, LZ4s each
//! entry, and reports the artefact size. `--write` emits it. `guids.tsv` is the whole manifest as
//! `guid<TAB>asset path`, which `viewer`'s `manifest` bin produces from `content.bundle`; it is a
//! lookup table, not a demand list — every `TerrainPlacement` slot in the bundle is baked. See
//! docs/guides/PLACEMENT-BAKE.md on why this is not demand-driven any more.
//!
//! **This is not part of the `worldgen` build and is not wired into any workspace.** It reads Unity
//! bundles through `viewer/crates/rustmap-assets`, whose path dependency cannot be spelled once for
//! both the main checkout and a git worktree — docs/guides/PLACEMENT-BAKE.md has the reasoning. `Cargo.toml`
//! here therefore carries a machine-local absolute path and is built on its own:
//!
//! ```text
//! cargo build --release --manifest-path tools/placementbake/Cargo.toml
//! ```
//!
//! The coupling between producer and port is the artefact, never the crate.

use rustmap_assets::serialized::CLASS_ASSETBUNDLE;
use rustmap_assets::texture::{Format, Texture};
use rustmap_assets::{assetbundle, cache, object};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// What the consumer reads out of each map, which is what gets stored.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// `DecodeShort` -> i16. r is the low byte, b the high byte; g and a are ignored.
    Short,
    /// `DecodeInt` -> i32, little-endian over rgba.
    Int,
    /// `DecodeVector` -> all four channels, kept as raw u8 and divided by 255 at read time.
    Vector,
    /// `DecodeVector(...).w` only — alphamap and blendmap are never read on any other channel.
    Alpha,
}

/// Which `TerrainPlacement` slot a container path fills, by its file name, or `None` if it is not a
/// slot at all.
///
/// Deliberately a closed list rather than a fallback. An open `_ => Vector` bakes `normaltexture`,
/// which no `Apply*` override ever reads, and would quietly accept any future file name as a splat.
fn kind_of(role: &str) -> Option<Kind> {
    Some(match role {
        r if r.contains("height") => Kind::Short,
        r if r.contains("topology") => Kind::Int,
        r if r.contains("blend") || r.contains("alpha") => Kind::Alpha,
        r if r.contains("splat") || r.contains("biome") => Kind::Vector,
        // `watertexture` is a real slot that nothing reads — `ApplyWater` is empty in both
        // `Monument` and `Mountain` — and `normaltexture` is not a slot at all.
        _ => return None,
    })
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// mip 0 as rgba8, however the texture is stored. Returns `(pixels, went_through_block_decode)`.
fn rgba8(t: &Texture, data: &[u8]) -> Option<(Vec<u8>, bool)> {
    let (w, h) = (t.width as usize, t.height as usize);
    let n = w * h;
    match t.format {
        Format::Rgba32 => (data.len() >= n * 4).then(|| (data[..n * 4].to_vec(), false)),
        Format::Rgb24 => (data.len() >= n * 3).then(|| {
            let mut out = vec![255u8; n * 4];
            for i in 0..n {
                out[i * 4..i * 4 + 3].copy_from_slice(&data[i * 3..i * 3 + 3]);
            }
            (out, false)
        }),
        Format::Alpha8 => (data.len() >= n).then(|| {
            let mut out = vec![0u8; n * 4];
            for i in 0..n {
                out[i * 4 + 3] = data[i];
            }
            (out, false)
        }),
        // Deterministic per spec, but it is still a decode: the artefact flags these.
        Format::Bc7 | Format::Dxt1 | Format::Dxt5 => {
            let mut argb = vec![0u32; n];
            let ok = match t.format {
                Format::Bc7 => texture2ddecoder::decode_bc7(data, w, h, &mut argb),
                Format::Dxt1 => texture2ddecoder::decode_bc1(data, w, h, &mut argb),
                _ => texture2ddecoder::decode_bc3(data, w, h, &mut argb),
            };
            ok.ok()?;
            let mut out = vec![0u8; n * 4];
            for (i, px) in argb.iter().enumerate() {
                out[i * 4] = (px >> 16) as u8;
                out[i * 4 + 1] = (px >> 8) as u8;
                out[i * 4 + 2] = *px as u8;
                out[i * 4 + 3] = (px >> 24) as u8;
            }
            Some((out, true))
        }
        _ => None,
    }
}

fn store(kind: Kind, px: &[u8]) -> Vec<u8> {
    let n = px.len() / 4;
    match kind {
        Kind::Short => (0..n).flat_map(|i| [px[i * 4], px[i * 4 + 2]]).collect(),
        Kind::Int => px.to_vec(),
        Kind::Vector => px.to_vec(),
        Kind::Alpha => (0..n).map(|i| px[i * 4 + 3]).collect(),
    }
}

fn main() -> std::io::Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let pos: Vec<&String> = argv.iter().filter(|s| !s.starts_with("--")).collect();
    let (bundle, guids) = (pos[0].as_str(), pos[1].as_str());
    let write = argv.iter().position(|s| s == "--write").and_then(|i| argv.get(i + 1)).cloned();
    // Writes one texture's bytes exactly as they come out of the bundle, before any decode. The
    // point is to let a second implementation re-derive the stored array from the same source
    // without sharing this file's channel order, sign or mip arithmetic.
    let dump_raw = argv.iter().position(|s| s == "--dump-raw").and_then(|i| argv.get(i + 1)).cloned();
    let cache_dir = PathBuf::from(std::env::temp_dir());

    // Asset path -> guid, over the WHOLE manifest. The bake used to be driven by the guids one
    // capture happened to reference, which made its content a function of that capture while
    // `cache_path` keys it on the bundle alone — so a short bake and a complete one landed on the
    // same path and were indistinguishable. That cost two stages: `power_sub_small_1`'s five
    // textures were in this bundle all along and simply nothing had asked for them. The bake is now
    // a function of the bundle, which is what its key already claimed.
    let wanted: BTreeMap<String, String> = std::fs::read_to_string(guids)?
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(g, p)| (p.trim().to_lowercase(), g.trim().to_string()))
        .collect();

    let cache::Unpacked { mut file, sf, payload } = cache::open(Path::new(bundle), &cache_dir)?;
    let ab = sf.objects.iter().find(|o| o.class_id == CLASS_ASSETBUNDLE).expect("AssetBundle");
    let entries = assetbundle::read(&mut file, ab.start, sf.base)?;

    let mut totals: BTreeMap<String, (usize, u64, u64)> = BTreeMap::new();
    let (mut raw, mut packed, mut blocked, mut skipped) = (0u64, 0u64, 0usize, 0usize);
    let mut body: Vec<u8> = Vec::new();
    let mut index: Vec<(Vec<u8>, String)> = Vec::new();

    for e in &entries {
        let key = e.path.to_lowercase();
        let Some(guid) = wanted.get(&key) else { continue };
        let Some(o) = sf.objects.iter().find(|o| o.path_id == e.path_id) else { continue };
        let Ok(v) = object::read(&mut file, sf.nodes(o), o.start, o.size, sf.base) else { continue };
        let Ok(t) = Texture::from_value(&v) else { continue };
        let role = key.rsplit('/').next().unwrap_or("").trim_end_matches(".png").to_string();
        let Some(kind) = kind_of(&role) else {
            skipped += 1;
            continue;
        };
        // Most of this bundle's textures carry their pixels inline, but not all: a streamed one has
        // an empty `image data` and an `m_StreamData` pointing into the CAB's `.resS`. Three
        // textures were being dropped with a warning because of it — two real `swamp_a` splat
        // slots. Node offsets run short by a per-bundle skew; `sf.skew` is the measured one.
        let inline = v.get("image data").and_then(object::Value::as_bytes).unwrap_or(&[]).to_vec();
        let data = if !inline.is_empty() {
            inline
        } else {
            let Some(base) = payload else {
                eprintln!("streamed but no .resS node in bundle: {}", e.path);
                continue;
            };
            let mut buf = vec![0u8; t.stream_size as usize];
            file.seek(SeekFrom::Start(base + t.stream_offset + sf.skew))?;
            file.read_exact(&mut buf)?;
            buf
        };
        if let Some(target) = dump_raw.as_deref() {
            if key.contains(target) {
                let meta = format!(
                    "{}\n{} {}x{} mips {} bytes {}\n",
                    e.path,
                    t.format.label(),
                    t.width,
                    t.height,
                    t.mip_count,
                    data.len()
                );
                std::fs::write("raw.meta", meta)?;
                std::fs::write("raw.bin", &data)?;
                println!("dumped {} ({} bytes) -> raw.bin", e.path, data.len());
                return Ok(());
            }
            continue;
        }
        let Some((px, block)) = rgba8(&t, &data) else {
            eprintln!("no decoder for {} on {}", t.format.label(), e.path);
            continue;
        };
        if block {
            blocked += 1;
        }
        let stored = store(kind, &px);
        let comp = lz4_flex::block::compress(&stored);
        let row = totals.entry(role.clone()).or_default();
        row.0 += 1;
        row.1 += stored.len() as u64;
        row.2 += comp.len() as u64;
        raw += stored.len() as u64;
        packed += comp.len() as u64;
        let mut record = Vec::with_capacity(52);
        for pair in guid.as_bytes().chunks(2) {
            record.push(u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap());
        }
        record.extend_from_slice(&t.width.to_le_bytes());
        record.extend_from_slice(&t.height.to_le_bytes());
        record.push(match kind {
            Kind::Short => 0,
            Kind::Int => 1,
            Kind::Vector => 2,
            Kind::Alpha => 3,
        });
        record.push(u8::from(block));
        record.extend_from_slice(&[0, 0]);
        record.extend_from_slice(&(body.len() as u64).to_le_bytes());
        record.extend_from_slice(&(stored.len() as u32).to_le_bytes());
        record.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        record.extend_from_slice(&fnv1a(&stored).to_le_bytes());
        assert_eq!(record.len(), 52);
        index.push((record, e.path.clone()));
        body.extend_from_slice(&comp);
    }

    println!("{:<26} {:>4} {:>13} {:>13}  ratio", "role", "n", "stored", "lz4");
    for (role, (n, r, c)) in &totals {
        println!("{role:<26} {n:>4} {r:>13} {c:>13}  {:.1}x", *r as f64 / *c as f64);
    }
    println!(
        "\nstored {:.1} MB   lz4 {:.1} MB   {:.1}x   {blocked} block-decoded   {skipped} not a slot (water/normal)",
        raw as f64 / 1e6,
        packed as f64 / 1e6,
        raw as f64 / packed as f64
    );

    if let Some(out) = write {
        let mut file: Vec<u8> = Vec::with_capacity(12 + index.len() * 52 + body.len());
        file.extend_from_slice(b"MAPXPLM1");
        file.extend_from_slice(&(index.len() as u32).to_le_bytes());
        for (record, _) in &index {
            file.extend_from_slice(record);
        }
        file.extend_from_slice(&body);
        std::fs::write(&out, &file)?;
        let names: Vec<String> = index.iter().map(|(_, p)| p.clone()).collect();
        std::fs::write(format!("{out}.paths"), names.join("\n"))?;
        println!("wrote {out}  {} entries  {} bytes", index.len(), file.len());
    }
    Ok(())
}
