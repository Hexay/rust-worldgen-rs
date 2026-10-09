//! lz4net's LZ4HC-32 encoder, transcribed from `LZ4ps.LZ4Codec` in the dedicated server's
//! `LZ4.dll`. `WorldSerialization.Save` writes with `LZ4StreamFlags.HighCompression`, and on a
//! 64-bit runtime `LZ4Codec.SelectCodec` resolves `encoderHC` to `Unsafe32LZ4Service`, i.e.
//! `Encode32HC` — the 32-bit variant, not the 64-bit one.
//!
//! Byte-exactness of a `.map` rests entirely on this reproducing that encoder's choices, so the
//! quirks are kept verbatim: the `src_p - 4` first-candidate test, the 256-attempt chain walk, and
//! the three-way match arbitration below.
//!
//! The safe (`LZ4ps`) spelling is the one transcribed because it is offset-based. It is
//! output-identical to the unsafe one: the only difference is that the unsafe literal copy writes
//! whole 8-byte words past the run, and every such byte is either overwritten by a later write or
//! lies beyond the returned length.

mod matcher;

use matcher::Hc;

const MINMATCH: i32 = 4;
const LASTLITERALS: i32 = 5;
const MFLIMIT: i32 = 12;
const OPTIMAL_ML: i32 = 18;
const MAX_DISTANCE: i32 = 65535;

struct Sink<'a> {
    dst: &'a mut [u8],
    p: i32,
    end: i32,
}

impl Sink<'_> {
    fn put(&mut self, value: u8) {
        self.dst[self.p as usize] = value;
        self.p += 1;
    }
}

/// One (literal run, match) pair. Returns 1 when the output would overrun, which aborts the whole
/// block exactly as the C# does.
fn encode_sequence(
    src: &[u8],
    out: &mut Sink<'_>,
    src_p: &mut i32,
    src_anchor: &mut i32,
    match_length: i32,
    src_ref: i32,
) -> i32 {
    let literals = *src_p - *src_anchor;
    let token = out.p;
    out.p += 1;
    if out.p + literals + 8 + (literals >> 8) > out.end {
        return 1;
    }

    if literals >= 15 {
        out.dst[token as usize] = 240;
        let mut n = literals - 15;
        while n > 254 {
            out.put(u8::MAX);
            n -= 255;
        }
        out.put(n as u8);
    } else {
        out.dst[token as usize] = (literals << 4) as u8;
    }

    if literals > 0 {
        let (from, to) = (*src_anchor as usize, out.p as usize);
        out.dst[to..to + literals as usize].copy_from_slice(&src[from..from + literals as usize]);
        out.p += literals;
    }

    let offset = (*src_p - src_ref) as u16;
    out.put(offset as u8);
    out.put((offset >> 8) as u8);

    let mut n = match_length - MINMATCH;
    if out.p + 6 + (literals >> 8) > out.end {
        return 1;
    }
    if n >= 15 {
        out.dst[token as usize] = out.dst[token as usize].wrapping_add(15);
        n -= 15;
        while n > 509 {
            out.put(u8::MAX);
            out.put(u8::MAX);
            n -= 510;
        }
        if n > 254 {
            n -= 255;
            out.put(u8::MAX);
        }
        out.put(n as u8);
    } else {
        out.dst[token as usize] = out.dst[token as usize].wrapping_add(n as u8);
    }

    *src_p += match_length;
    *src_anchor = *src_p;
    0
}

/// `LZ4_compressHCCtx_32`. Returns the compressed length, or 0 when it does not fit in `dst`.
/// `dst` may be longer than `dst_len`; only the first `dst_len` bytes are ever considered
/// available, which is what the game's `dst_maxlen` means.
pub(crate) fn compress_hc32(src: &[u8], dst: &mut [u8], dst_len: i32) -> i32 {
    let mut ctx = Hc::new(src);
    let src_end = ctx.src_end;
    let mflimit = src_end - MFLIMIT;
    let mut out = Sink { dst, p: 0, end: dst_len };

    let mut src_anchor = 0i32;
    let mut src_p = 1i32;
    let (mut src_match, mut matchpos, mut startpos, mut matchpos2, mut startpos2) = (0, 0, 0, 0, 0);

    while src_p < mflimit {
        let mut len = ctx.insert_and_find_best_match(src_p, &mut src_match);
        if len == 0 {
            src_p += 1;
            continue;
        }
        let mut back_p = src_p;
        let mut back_match = src_match;
        let mut back_len = len;

        loop {
            let mut len2 = if src_p + len < mflimit {
                ctx.insert_and_get_wider_match(
                    src_p + len - 2,
                    src_p + 1,
                    len,
                    &mut matchpos,
                    &mut startpos,
                )
            } else {
                len
            };
            if len2 == len {
                if encode_sequence(src, &mut out, &mut src_p, &mut src_anchor, len, src_match) == 0 {
                    break;
                }
                return 0;
            }
            if back_p < src_p && startpos < src_p + back_len {
                src_p = back_p;
                src_match = back_match;
                len = back_len;
            }
            if startpos - src_p < 3 {
                len = len2;
                src_p = startpos;
                src_match = matchpos;
                continue;
            }

            let mut len3;
            let mut fall_through = false;
            loop {
                if startpos - src_p < OPTIMAL_ML {
                    let mut cut = len;
                    if cut > OPTIMAL_ML {
                        cut = OPTIMAL_ML;
                    }
                    if src_p + cut > startpos + len2 - MINMATCH {
                        cut = startpos - src_p + len2 - MINMATCH;
                    }
                    let correction = cut - (startpos - src_p);
                    if correction > 0 {
                        startpos += correction;
                        matchpos += correction;
                        len2 -= correction;
                    }
                }
                len3 = if startpos + len2 < mflimit {
                    ctx.insert_and_get_wider_match(
                        startpos + len2 - 3,
                        startpos,
                        len2,
                        &mut matchpos2,
                        &mut startpos2,
                    )
                } else {
                    len2
                };
                if len3 == len2 {
                    break;
                }
                if startpos2 < src_p + len + 3 {
                    if startpos2 < src_p + len {
                        startpos = startpos2;
                        matchpos = matchpos2;
                        len2 = len3;
                        continue;
                    }
                    fall_through = true;
                    break;
                }
                if startpos < src_p + len {
                    if startpos - src_p < 15 {
                        if len > OPTIMAL_ML {
                            len = OPTIMAL_ML;
                        }
                        if src_p + len > startpos + len2 - MINMATCH {
                            len = startpos - src_p + len2 - MINMATCH;
                        }
                        let correction = len - (startpos - src_p);
                        if correction > 0 {
                            startpos += correction;
                            matchpos += correction;
                            len2 -= correction;
                        }
                    } else {
                        len = startpos - src_p;
                    }
                }
                if encode_sequence(src, &mut out, &mut src_p, &mut src_anchor, len, src_match) != 0 {
                    return 0;
                }
                src_p = startpos;
                src_match = matchpos;
                len = len2;
                startpos = startpos2;
                matchpos = matchpos2;
                len2 = len3;
            }

            if fall_through {
                // The `IL_01d5` arm: three overlapping matches, keep the third and re-enter.
                if startpos < src_p + len {
                    let correction = src_p + len - startpos;
                    startpos += correction;
                    matchpos += correction;
                    len2 -= correction;
                    if len2 < MINMATCH {
                        startpos = startpos2;
                        matchpos = matchpos2;
                        len2 = len3;
                    }
                }
                if encode_sequence(src, &mut out, &mut src_p, &mut src_anchor, len, src_match) != 0 {
                    return 0;
                }
                src_p = startpos2;
                src_match = matchpos2;
                len = len3;
                back_p = startpos;
                back_match = matchpos;
                back_len = len2;
                continue;
            }

            if startpos < src_p + len {
                len = startpos - src_p;
            }
            if encode_sequence(src, &mut out, &mut src_p, &mut src_anchor, len, src_match) != 0 {
                return 0;
            }
            src_p = startpos;
            if encode_sequence(src, &mut out, &mut src_p, &mut src_anchor, len2, matchpos) == 0 {
                break;
            }
            return 0;
        }
    }

    let mut tail = src_end - src_anchor;
    if out.p as i64 + tail as i64 + 1 + ((tail + 255 - 15) / 255) as i64 > dst_len as i64 {
        return 0;
    }
    if tail >= 15 {
        out.put(240);
        tail -= 15;
        while tail > 254 {
            out.put(u8::MAX);
            tail -= 255;
        }
        out.put(tail as u8);
    } else {
        out.put((tail << 4) as u8);
    }
    let (from, to, n) = (src_anchor as usize, out.p as usize, (src_end - src_anchor) as usize);
    out.dst[to..to + n].copy_from_slice(&src[from..from + n]);
    out.p += src_end - src_anchor;
    out.p
}
