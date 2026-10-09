//! LZ4 block decoder — enough to read back what `lz4hc` writes and what the game wrote. The
//! encoder is the part that has to be bit-exact; decoding has only one right answer.

pub(crate) fn decompress_into(src: &[u8], dst: &mut [u8]) -> Result<usize, String> {
    let (mut s, mut d) = (0usize, 0usize);

    while s < src.len() {
        let token = src[s];
        s += 1;

        let mut literals = (token >> 4) as usize;
        if literals == 15 {
            loop {
                let b = *src.get(s).ok_or("truncated literal length")?;
                s += 1;
                literals += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        if s + literals > src.len() || d + literals > dst.len() {
            return Err("literal run overruns".into());
        }
        dst[d..d + literals].copy_from_slice(&src[s..s + literals]);
        s += literals;
        d += literals;

        // The last sequence of a block is literals only, with no match to follow.
        if s >= src.len() {
            break;
        }

        let offset = u16::from_le_bytes([src[s], src[s + 1]]) as usize;
        s += 2;
        if offset == 0 || offset > d {
            return Err("bad match offset".into());
        }

        let mut length = (token & 0x0F) as usize;
        if length == 15 {
            loop {
                let b = *src.get(s).ok_or("truncated match length")?;
                s += 1;
                length += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        length += 4;
        if d + length > dst.len() {
            return Err("match overruns".into());
        }
        // Byte-at-a-time: LZ4 matches may overlap their own output (offset < length).
        for i in 0..length {
            dst[d + i] = dst[d + i - offset];
        }
        d += length;
    }
    Ok(d)
}
