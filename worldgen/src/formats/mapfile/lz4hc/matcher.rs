//! The LZ4HC match finder: the hash head table, the 64 K chain, and the two searches
//! `LZ4_compressHCCtx_32` arbitrates between. Transcribed from `LZ4ps.LZ4Codec`; see the parent
//! module for why that spelling and not the unsafe one.

use super::{LASTLITERALS, MAX_DISTANCE, MINMATCH};

const DEBRUIJN_TABLE_32: [i32; 32] = [
    0, 0, 3, 0, 3, 1, 3, 0, 3, 2, 2, 1, 3, 2, 0, 1, 3, 3, 1, 2, 2, 2, 2, 0, 3, 1, 2, 0, 1, 0, 1, 1,
];

const MAX_NB_ATTEMPTS: i32 = 256;

fn peek4(src: &[u8], i: i32) -> u32 {
    let i = i as usize;
    u32::from_le_bytes([src[i], src[i + 1], src[i + 2], src[i + 3]])
}

fn hash4(value: u32) -> usize {
    ((value as i32).wrapping_mul(-1640531535) as u32 >> 17) as usize
}

/// Byte index of the lowest set bit, via the de Bruijn table the C# uses.
fn first_diff_byte(xor: i32) -> i32 {
    DEBRUIJN_TABLE_32[(xor.isolate_lowest_one().wrapping_mul(125613361) as u32 >> 27) as usize]
}

pub(super) struct Hc<'a> {
    src: &'a [u8],
    pub(super) src_end: i32,
    src_lastliterals: i32,
    hash_table: Vec<i32>,
    chain_table: Vec<u16>,
    next_to_update: i32,
}

impl<'a> Hc<'a> {
    pub(super) fn new(src: &'a [u8]) -> Self {
        let src_end = src.len() as i32;
        Hc {
            src,
            src_end,
            src_lastliterals: src_end - LASTLITERALS,
            hash_table: vec![0i32; 32768],
            chain_table: vec![u16::MAX; 65536],
            next_to_update: 1,
        }
    }

    fn insert(&mut self, src_p: i32) {
        let mut i = self.next_to_update;
        while i < src_p {
            let h = hash4(peek4(self.src, i));
            let mut delta = i - self.hash_table[h];
            if delta > MAX_DISTANCE {
                delta = MAX_DISTANCE;
            }
            self.chain_table[(i & 0xFFFF) as usize] = delta as u16;
            self.hash_table[h] = i;
            i += 1;
        }
        self.next_to_update = i;
    }

    fn common_length(&self, p1: i32, mut p2: i32) -> i32 {
        let src = self.src;
        let last = self.src_lastliterals;
        let mut p = p1;
        while p < last - 3 {
            let xor = (peek4(src, p2) ^ peek4(src, p)) as i32;
            if xor == 0 {
                p += 4;
                p2 += 4;
                continue;
            }
            return p + first_diff_byte(xor) - p1;
        }
        if p < last - 1
            && src[p2 as usize] == src[p as usize]
            && src[p2 as usize + 1] == src[p as usize + 1]
        {
            p += 2;
            p2 += 2;
        }
        if p < last && src[p2 as usize] == src[p as usize] {
            p += 1;
        }
        p - p1
    }

    pub(super) fn insert_and_find_best_match(&mut self, src_p: i32, src_match: &mut i32) -> i32 {
        let mut attempts = MAX_NB_ATTEMPTS;
        let mut first_len = 0;
        let mut longest = 0;
        let mut delta: u16 = 0;

        self.insert(src_p);
        let mut cand = self.hash_table[hash4(peek4(self.src, src_p))];

        // `src_p - 4`, not `src_p - MAX_DISTANCE`: lz4net's own deviation from upstream LZ4HC.
        if cand >= src_p - 4 {
            if peek4(self.src, cand) == peek4(self.src, src_p) {
                delta = (src_p - cand) as u16;
                longest = self.common_length(src_p + MINMATCH, cand + MINMATCH) + MINMATCH;
                first_len = longest;
                *src_match = cand;
            }
            cand -= self.chain_table[(cand & 0xFFFF) as usize] as i32;
        }

        while cand >= src_p - MAX_DISTANCE && attempts != 0 {
            attempts -= 1;
            if self.src[(cand + longest) as usize] == self.src[(src_p + longest) as usize]
                && peek4(self.src, cand) == peek4(self.src, src_p)
            {
                let len = self.common_length(src_p + MINMATCH, cand + MINMATCH) + MINMATCH;
                if len > longest {
                    longest = len;
                    *src_match = cand;
                }
            }
            cand -= self.chain_table[(cand & 0xFFFF) as usize] as i32;
        }

        if first_len != 0 {
            let mut i = src_p;
            let end = src_p + first_len - 3;
            while i < end - delta as i32 {
                self.chain_table[(i & 0xFFFF) as usize] = delta;
                i += 1;
            }
            loop {
                self.chain_table[(i & 0xFFFF) as usize] = delta;
                self.hash_table[hash4(peek4(self.src, i))] = i;
                i += 1;
                if i >= end {
                    break;
                }
            }
            self.next_to_update = end;
        }
        longest
    }

    pub(super) fn insert_and_get_wider_match(
        &mut self,
        src_p: i32,
        start_limit: i32,
        mut longest: i32,
        matchpos: &mut i32,
        startpos: &mut i32,
    ) -> i32 {
        let last = self.src_lastliterals;
        let mut attempts = MAX_NB_ATTEMPTS;
        let back = src_p - start_limit;

        self.insert(src_p);
        let mut cand = self.hash_table[hash4(peek4(self.src, src_p))];

        while cand >= src_p - MAX_DISTANCE && attempts != 0 {
            attempts -= 1;
            if self.src[(start_limit + longest) as usize]
                == self.src[(cand - back + longest) as usize]
                && peek4(self.src, cand) == peek4(self.src, src_p)
            {
                let mut a = cand + MINMATCH;
                let mut b = src_p + MINMATCH;
                let mut start = src_p;
                loop {
                    if b < last - 3 {
                        let xor = (peek4(self.src, a) ^ peek4(self.src, b)) as i32;
                        if xor == 0 {
                            b += 4;
                            a += 4;
                            continue;
                        }
                        b += first_diff_byte(xor);
                        break;
                    }
                    if b < last - 1
                        && self.src[a as usize] == self.src[b as usize]
                        && self.src[a as usize + 1] == self.src[b as usize + 1]
                    {
                        b += 2;
                        a += 2;
                    }
                    if b < last && self.src[a as usize] == self.src[b as usize] {
                        b += 1;
                    }
                    break;
                }
                // Extend backwards as far as the two runs agree.
                a = cand;
                while start > start_limit
                    && a > 0
                    && self.src[start as usize - 1] == self.src[a as usize - 1]
                {
                    start -= 1;
                    a -= 1;
                }
                if b - start > longest {
                    longest = b - start;
                    *matchpos = a;
                    *startpos = start;
                }
            }
            cand -= self.chain_table[(cand & 0xFFFF) as usize] as i32;
        }
        longest
    }
}
