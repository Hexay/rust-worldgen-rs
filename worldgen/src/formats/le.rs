//! Packed little-endian scalar arrays.

/// Decodes `bytes` as packed `N`-byte values, e.g. `le::values(bytes, f32::from_le_bytes)`.
/// A trailing partial value is ignored.
pub fn values<'a, T: 'a, const N: usize>(
    bytes: &'a [u8],
    decode: impl Fn([u8; N]) -> T + 'a,
) -> impl Iterator<Item = T> + 'a {
    bytes.as_chunks::<N>().0.iter().map(move |c| decode(*c))
}
