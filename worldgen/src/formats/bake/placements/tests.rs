use super::*;
use crate::formats::mapfile::lz4hc;
use crate::unity::lerp;

/// One entry, built here rather than baked, so the reader is tested without a 256 MB fixture.
fn artefact(guid: &str, width: i32, height: i32, kind: Kind, stored: &[u8]) -> Vec<u8> {
    let mut packed = vec![0u8; stored.len() * 2 + 64];
    let capacity = packed.len() as i32;
    let packed_len = lz4hc::compress_hc32(stored, &mut packed, capacity) as usize;
    packed.truncate(packed_len);

    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&1u32.to_le_bytes());
    for pair in guid.as_bytes().chunks(2) {
        out.push(u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap());
    }
    out.extend_from_slice(&(width as u32).to_le_bytes());
    out.extend_from_slice(&(height as u32).to_le_bytes());
    out.push(match kind {
        Kind::Short => 0,
        Kind::Int => 1,
        Kind::Vector => 2,
        Kind::Alpha => 3,
    });
    out.push(0);
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&0u64.to_le_bytes());
    out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    out.extend_from_slice(&(packed_len as u32).to_le_bytes());
    out.extend_from_slice(&fnv1a(stored).to_le_bytes());
    out.extend_from_slice(&packed);
    out
}

fn write(name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// A 4x4 height map whose texel (x,z) holds the short `x * 1000 + z * 100`.
fn height_map() -> (Vec<u8>, Vec<i16>) {
    let mut shorts = Vec::new();
    for y in 0..4i32 {
        for x in 0..4i32 {
            shorts.push((x * 1000 + y * 100) as i16);
        }
    }
    (shorts.iter().flat_map(|s| s.to_le_bytes()).collect(), shorts)
}

#[test]
fn round_trips_an_entry_and_checks_its_own_checksum() {
    let (stored, shorts) = height_map();
    let guid = "0a20bb20e275848f787e6880ee1bed3d";
    let path = write("mapx-placementmaps-roundtrip.bin", &artefact(guid, 4, 4, Kind::Short, &stored));
    let bake = Bake::open(&path).unwrap();

    assert_eq!(bake.entries.len(), 1);
    assert_eq!(bake.entry(guid).unwrap().guid, guid);
    assert!(!bake.entry(guid).unwrap().block_decoded);

    let map = bake.load(guid).unwrap();
    assert_eq!((map.width, map.height), (4, 4));
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(map.get_short(x, y), shorts[(y * 4 + x) as usize] as i32);
        }
    }
}

#[test]
fn rejects_a_truncated_or_corrupt_artefact() {
    let (stored, _) = height_map();
    let guid = "0a20bb20e275848f787e6880ee1bed3d";
    let mut bytes = artefact(guid, 4, 4, Kind::Short, &stored);
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    let path = write("mapx-placementmaps-corrupt.bin", &bytes);
    let bake = Bake::open(&path).unwrap();
    assert!(bake.load(guid).is_err(), "a flipped payload byte must not read as data");

    let path = write("mapx-placementmaps-nonsense.bin", b"not a bake at all");
    assert!(Bake::open(&path).is_err());
}

/// The cache key must move when a bundle is replaced by a game update and stay put otherwise.
#[test]
fn cache_key_tracks_the_bundle_not_just_its_name() {
    let dir = std::env::temp_dir();
    let one = dir.join("mapx-placementmaps-key-a.bundle");
    let two = dir.join("mapx-placementmaps-key-b.bundle");
    std::fs::write(&one, b"aaaa").unwrap();
    std::fs::write(&two, b"aaaa").unwrap();
    let before = cache_path(&[one.as_path()]).unwrap();

    assert_eq!(before, cache_path(&[one.as_path()]).unwrap(), "key must be stable");
    assert_ne!(before, cache_path(&[two.as_path()]).unwrap(), "path is part of the key");

    std::fs::write(&one, b"aaaaaaaa").unwrap();
    assert_ne!(before, cache_path(&[one.as_path()]).unwrap(), "a rewritten bundle must re-key");
}

/// `DecodeShort` builds the short from r and **b**. Reading r and g instead is the obvious wrong
/// transcription and it happens to agree whenever the high byte is zero, so the check uses a value
/// whose high byte is not.
#[test]
fn decode_short_reads_r_and_b_not_r_and_g() {
    let stored: Vec<u8> = vec![0x2e, 0x7f]; // 32558
    let guid = "00112233445566778899aabbccddeeff";
    let path = write("mapx-placementmaps-short.bin", &artefact(guid, 1, 1, Kind::Short, &stored));
    let map = Bake::open(&path).unwrap().load(guid).unwrap();
    assert_eq!(map.colour(0, 0), [0x2e, 0, 0x7f, 0]);
    assert_eq!(map.get_short(0, 0), 32558);
}

/// 32766 is `BitUtility.Float2Short(1.0f)`, so full scale must come back as exactly 1.0 — the
/// property the real bake was validated against.
#[test]
fn full_scale_short_is_exactly_one() {
    let stored: Vec<u8> = 32766i16.to_le_bytes().to_vec();
    let guid = "00112233445566778899aabbccddeeff";
    let path = write("mapx-placementmaps-full.bin", &artefact(guid, 1, 1, Kind::Short, &stored));
    let map = Bake::open(&path).unwrap().load(guid).unwrap();
    assert_eq!(map.get_half(0, 0), 1.0);
}

/// `Byte2Float` is `* 0.003921569f`, which is not `/ 255f`: 254 is the smallest byte where the two
/// spellings disagree in the last bit.
#[test]
fn byte2float_is_a_multiply_not_a_divide() {
    let stored: Vec<u8> = vec![254, 1, 128, 255];
    let guid = "00112233445566778899aabbccddeeff";
    let path = write("mapx-placementmaps-vec.bin", &artefact(guid, 1, 1, Kind::Vector, &stored));
    let map = Bake::open(&path).unwrap().load(guid).unwrap();
    let v = map.get_vector(0, 0);
    assert_eq!(v[0], 254f32 * 0.003921569f32);
    assert_eq!(v[3], 255f32 * 0.003921569f32);
    assert_ne!(v[0].to_bits(), (254.0f32 / 255.0f32).to_bits());
}

#[test]
fn decode_int_is_little_endian_over_rgba() {
    let stored: Vec<u8> = vec![0x00, 0x04, 0x20, 0x00];
    let guid = "00112233445566778899aabbccddeeff";
    let path = write("mapx-placementmaps-int.bin", &artefact(guid, 1, 1, Kind::Int, &stored));
    let map = Bake::open(&path).unwrap().load(guid).unwrap();
    assert_eq!(map.get_int(0, 0), 0x0020_0400);
}

/// The interpolators clamp into `1..=res-2`, so the outer ring is unreachable and both ends of the
/// unit square read the same interior texel. Pinned because it looks like an off-by-one.
#[test]
fn interpolation_never_reaches_the_outer_ring() {
    let (stored, _) = height_map();
    let guid = "00112233445566778899aabbccddeeff";
    let path = write("mapx-placementmaps-clamp.bin", &artefact(guid, 4, 4, Kind::Short, &stored));
    let map = Bake::open(&path).unwrap().load(guid).unwrap();

    // x = 0 truncates to texel 0, which clamps to 1; x = 1 lands on 3 and clamps back to 2.
    assert_eq!(map.get_interpolated_half(0.0, 0.0), map.get_half(1, 1));
    assert_eq!(map.get_interpolated_half(1.0, 1.0), map.get_half(2, 2));
    assert_eq!(map.get_interpolated_int(0.0, 0.0), map.get_int(1, 1));
    assert_eq!(map.get_interpolated_int(1.0, 1.0), map.get_int(2, 2));
}

/// Bilinear on the diagonal must sit between its corners and match the Mono `Mathf.Lerp` chain,
/// which widens to double inside and narrows once per call.
#[test]
fn interpolated_half_matches_the_mono_lerp_chain() {
    let (stored, _) = height_map();
    let guid = "00112233445566778899aabbccddeeff";
    let path = write("mapx-placementmaps-bilinear.bin", &artefact(guid, 4, 4, Kind::Short, &stored));
    let map = Bake::open(&path).unwrap().load(guid).unwrap();

    let (x, y) = (0.5f32, 0.5f32);
    let num = x * 3.0;
    let num2 = y * 3.0;
    let (x0, y0) = (num as i32, num2 as i32);
    let (x1, y1) = ((x0 + 1).min(2), (y0 + 1).min(2));
    let expect = lerp(
        lerp(map.get_half(x0, y0), map.get_half(x1, y0), num - x0 as f32),
        lerp(map.get_half(x0, y1), map.get_half(x1, y1), num - x0 as f32),
        num2 - y0 as f32,
    );
    assert_eq!(map.get_interpolated_half(x, y), expect);
}
