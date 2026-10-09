use super::*;

fn sample() -> Map {
    // Two blocks' worth of layer, so the chunking is exercised rather than assumed.
    let ramp: Vec<u8> = (0..chunks::BLOCK_SIZE + 12345).map(|i| (i / 97) as u8).collect();
    Map {
        version: CURRENT_VERSION,
        timestamp_ms: 1_788_264_902_391,
        world: WorldData {
            size: 1000,
            maps: vec![
                MapData { name: "height".into(), data: ramp },
                MapData { name: "water".into(), data: vec![0u8; 65536] },
            ],
            prefabs: vec![PrefabData {
                category: "Monument".into(),
                id: 2958463062,
                position: Vector { x: 34.5504, y: 0.73, z: 130.59256 },
                rotation: Vector { x: 0.0, y: 274.376984, z: 0.0 },
                scale: Vector { x: 1.0, y: 1.0, z: 1.0 },
            }],
            paths: vec![PathData {
                name: "Road 0".into(),
                spline: true,
                start: true,
                end: true,
                width: 10.0,
                inner_padding: 1.0,
                outer_padding: 1.0,
                inner_fade: 1.0,
                outer_fade: 8.0,
                random_scale: 0.75,
                terrain_offset: -0.125,
                splat: 128,
                topology: 2048,
                nodes: vec![Vector { x: 111.449478, y: 4.71681356, z: 15.0868893 }],
                ..PathData::default()
            }],
        },
    }
}

#[test]
fn round_trips() {
    let map = sample();
    let bytes = write(&map, Par::new(1));
    let back = read(&bytes).expect("reads back");

    assert_eq!(back.version, map.version);
    assert_eq!(back.timestamp_ms, map.timestamp_ms);
    assert_eq!(back.world.size, map.world.size);
    assert_eq!(back.world.map("height"), map.world.map("height"));
    assert_eq!(back.world.map("water"), map.world.map("water"));
    assert_eq!(back.world.prefabs.len(), 1);
    assert_eq!(back.world.paths[0].nodes.len(), 1);
    assert_eq!(write(&back, Par::new(1)), bytes);
}

#[test]
fn threads_do_not_move_the_bytes() {
    let map = sample();
    assert_eq!(write(&map, Par::new(4)), write(&map, Par::new(1)));
}

/// A writer that ignored its input would pass `round_trips` too.
#[test]
fn one_flipped_byte_moves_the_output() {
    let map = sample();
    let bytes = write(&map, Par::new(1));
    let mut perturbed = map.clone();
    perturbed.world.maps[0].data[0] ^= 0xFF;
    assert_ne!(write(&perturbed, Par::new(1)), bytes);
}

/// Nested message lengths occupy a fixed 5-byte slot, padded with continuation bits — not the
/// minimal varint standard protobuf writers emit. Getting this wrong still round-trips through a
/// tolerant reader, so it is asserted directly.
#[test]
fn nested_lengths_use_five_bytes() {
    let world = WorldData {
        size: 0,
        maps: vec![MapData { name: "a".into(), data: vec![1, 2, 3] }],
        ..WorldData::default()
    };
    let bytes = proto::serialize(&world);
    // tag 0x12, five length bytes for 8, then `0a 01 61` and `12 03 01 02 03`.
    assert_eq!(bytes[0], 0x12);
    assert_eq!(&bytes[1..6], &[0x88, 0x80, 0x80, 0x80, 0x00]);
    assert_eq!(bytes.len(), 6 + 8);
}
