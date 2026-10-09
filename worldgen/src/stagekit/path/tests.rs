use super::PathInterpolator;
use crate::unity::v3;

/// 4500/555's Road 12, trimmed to start at index 3: the game's `StartOffset` is `41b4a53a`, read off
/// the one spawn it moved (record 36534, whose `GetTangent` lands one `num` ulp higher). The f32
/// spelling rounds `Length * 3` first and gives `41b4a539`, so it has to stay wrong here.
#[test]
fn start_offset_narrows_once() {
    let mut path = PathInterpolator::new((0..144).map(|i| v3(i as f32, 0.0, 0.0)).collect());
    path.length = f32::from_bits(0x4486_8b0f);
    path.trim = Some((3, path.default_max_index()));
    assert_eq!(path.default_max_index(), 143);
    assert_eq!(path.start_offset().to_bits(), 0x41b4_a53a);

    let f32_spelling = path.length * 3.0 / 143.0;
    assert_eq!(f32_spelling.to_bits(), 0x41b4_a539, "the two spellings agree here; the test proves nothing");

    path.trim = Some((0, 140));
    assert_eq!(path.end_offset(), path.offset_of(3));
}
