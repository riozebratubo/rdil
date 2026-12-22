//! Deflate (RFC 1951) and zlib framing (RFC 1950): rdil's own compressor (DIL's
//! dil_deflate.h / .cpp), the writing half of what `inflate` reads. What the PNG and zip
//! writers need, and nothing a general zlib offers beyond that (no streaming, no presets,
//! no dictionary). Its output is DIL's byte for byte.
//!
//! The shape of it: the input is cut into blocks of up to `BLOCK_SYMBOLS` LZ77 symbols.
//! Matching uses a hash of the next three bytes into chains through a 32 KB window, walked
//! up to a depth the level sets, with one step of lazy matching (a match at the next byte
//! that is longer wins). Each block's literal/length and distance frequencies build two
//! Huffman codes limited to 15 bits (zlib's own overflow repair: move codes down a length
//! until the Kraft sum fits), the code lengths themselves run-length coded and Huffman
//! coded with a third code limited to 7 bits. A block whose coded size is not smaller than
//! storing it is stored.

// index loops follow the C they mirror
#![allow(clippy::needless_range_loop)]

use std::cmp::Reverse;
use std::collections::BinaryHeap;

const WINDOW: usize = 32768;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const HASH_SIZE: usize = 1 << 15;
const BLOCK_SYMBOLS: usize = 16384;

// length codes 257..285: base length and extra bits
const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
// distance codes 0..29
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
// the order the code-length code's lengths are written in
const CL_ORDER: [u8; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];

/// 3..258 -> 0..28
fn len_code(len: u16) -> usize {
    let mut i = 28;
    while LEN_BASE[i] > len {
        i -= 1;
    }
    i
}

/// 1..32768 -> 0..29
fn dist_code(dist: u32) -> usize {
    let mut i = 29;
    while DIST_BASE[i] as u32 > dist {
        i -= 1;
    }
    i
}

/// LSB-first bit writer, as deflate packs its bits.
#[derive(Default)]
struct Bits {
    acc: u64,
    n: u32,
}

impl Bits {
    fn put(&mut self, out: &mut Vec<u8>, value: u32, count: u32) {
        self.acc |= (value as u64) << self.n;
        self.n += count;
        while self.n >= 8 {
            out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }
    /// A Huffman code: written most significant bit first, so reversed here.
    fn code(&mut self, out: &mut Vec<u8>, code: u16, len: u8) {
        let mut r = 0u32;
        for i in 0..len as u32 {
            r |= ((code as u32 >> i) & 1) << (len as u32 - 1 - i);
        }
        self.put(out, r, len as u32);
    }
    fn align(&mut self, out: &mut Vec<u8>) {
        if self.n > 0 {
            out.push(self.acc as u8);
            self.acc = 0;
            self.n = 0;
        }
    }
}

/// Code lengths for `freq`, none longer than `limit`: a Huffman tree built the usual way,
/// then zlib's repair when it came out too deep.
fn build_lengths(freq: &[u32], limit: usize, lens: &mut [u8]) {
    lens.fill(0);
    // (frequency, left, right); a leaf has no children
    let mut nodes: Vec<(u32, i32, i32)> = Vec::new();
    let mut leaf_sym = Vec::new();
    for (i, &f) in freq.iter().enumerate() {
        if f > 0 {
            nodes.push((f, -1, -1));
            leaf_sym.push(i);
        }
    }
    if nodes.is_empty() {
        return;
    }
    if nodes.len() == 1 {
        lens[leaf_sym[0]] = 1;
        return;
    }
    // the two least frequent nodes (the earlier made of equals) joined, until one is left
    let mut heap: BinaryHeap<Reverse<(u32, usize)>> = nodes.iter().enumerate().map(|(i, n)| Reverse((n.0, i))).collect();
    while heap.len() > 1 {
        let Reverse((fa, a)) = heap.pop().expect("two nodes");
        let Reverse((fb, b)) = heap.pop().expect("two nodes");
        nodes.push((fa.wrapping_add(fb), a as i32, b as i32));
        heap.push(Reverse((fa.wrapping_add(fb), nodes.len() - 1)));
    }

    // leaf depths, walking down from the root (the last node made)
    let mut depth = vec![0usize; nodes.len()];
    let mut count = [0i64; 64];
    for i in (0..nodes.len()).rev() {
        let (_, left, right) = nodes[i];
        if left >= 0 {
            depth[left as usize] = depth[i] + 1;
            depth[right as usize] = depth[i] + 1;
        } else {
            count[depth[i].min(63)] += 1;
        }
    }

    // too deep: fold everything past the limit into it, then trade codes until the Kraft
    // sum is exactly 1 again
    for d in limit + 1..64 {
        count[limit] += count[d];
        count[d] = 0;
    }
    let mut total: u64 = 0;
    for d in 1..=limit {
        total += (count[d] as u64) << (limit - d);
    }
    while total > 1u64 << limit {
        count[limit] -= 1;
        for d in (1..limit).rev() {
            if count[d] > 0 {
                count[d] -= 1;
                count[d + 1] += 2;
                break;
            }
        }
        total -= 1;
    }

    // the most frequent symbols get the shortest codes
    let mut syms = leaf_sym;
    syms.sort_by(|&a, &b| freq[b].cmp(&freq[a])); // stable
    let mut k = 0;
    for d in 1..=limit {
        let mut c = 0;
        while c < count[d] && k < syms.len() {
            lens[syms[k]] = d as u8;
            k += 1;
            c += 1;
        }
    }
}

/// Canonical codes from lengths (RFC 1951 3.2.2).
fn build_codes(lens: &[u8], codes: &mut [u16]) {
    let mut bl_count = [0i32; 16];
    for &l in lens {
        bl_count[l as usize] += 1;
    }
    bl_count[0] = 0;
    let mut next = [0i32; 16];
    let mut code = 0;
    for b in 1..16 {
        code = (code + bl_count[b - 1]) << 1;
        next[b] = code;
    }
    for (i, &l) in lens.iter().enumerate() {
        codes[i] = if l != 0 {
            let c = next[l as usize];
            next[l as usize] += 1;
            c as u16
        } else {
            0
        };
    }
}

/// An LZ77 symbol: a literal byte (dist 0) or a match of `len` bytes `dist` back.
#[derive(Clone, Copy)]
struct Sym {
    /// the byte, for a literal; 3..258 for a match
    len: u16,
    /// 0 for a literal; 1..32768
    dist: u16,
}

/// A stored block (or several, of up to 65535 bytes each) of `raw`.
fn write_stored(bits: &mut Bits, out: &mut Vec<u8>, raw: &[u8], last: bool) {
    let mut done = 0;
    loop {
        let n = (raw.len() - done).min(65535);
        let fin = last && done + n == raw.len();
        bits.put(out, fin as u32, 1);
        bits.put(out, 0, 2);
        bits.align(out);
        out.push((n & 0xFF) as u8);
        out.push((n >> 8) as u8);
        out.push((!n & 0xFF) as u8);
        out.push(((!n >> 8) & 0xFF) as u8);
        out.extend_from_slice(&raw[done..done + n]);
        done += n;
        if done >= raw.len() {
            break;
        }
    }
}

/// One block's symbols, Huffman coded, or stored when that is not bigger.
fn write_block(bits: &mut Bits, out: &mut Vec<u8>, syms: &[Sym], raw: &[u8], last: bool) {
    let mut lf = [0u32; 286];
    let mut df = [0u32; 30];
    for s in syms {
        if s.dist == 0 {
            lf[s.len as usize] += 1;
        } else {
            lf[257 + len_code(s.len)] += 1;
            df[dist_code(s.dist as u32)] += 1;
        }
    }
    lf[256] = 1; // end of block

    let (mut ll, mut dl) = ([0u8; 286], [0u8; 30]);
    build_lengths(&lf, 15, &mut ll);
    build_lengths(&df, 15, &mut dl);
    // A block with no distances still sends one distance code, and a distance code alone
    // is given a second so the code is complete enough for every inflater.
    let used = dl.iter().filter(|&&l| l != 0).count();
    if used == 0 {
        dl[0] = 1;
        dl[1] = 1;
    } else if used == 1 {
        if let Some(l) = dl.iter_mut().find(|l| **l == 0) {
            *l = 1;
        }
        for l in dl.iter_mut().filter(|l| **l != 0) {
            *l = 1;
        }
    }

    let mut hlit = 286;
    while hlit > 257 && ll[hlit - 1] == 0 {
        hlit -= 1;
    }
    let mut hdist = 30;
    while hdist > 1 && dl[hdist - 1] == 0 {
        hdist -= 1;
    }

    // the two length lists, run-length coded (16: repeat the previous 3-6 times, 17: 3-10
    // zeros, 18: 11-138 zeros): (symbol, extra)
    let mut all = Vec::with_capacity(hlit + hdist);
    all.extend_from_slice(&ll[..hlit]);
    all.extend_from_slice(&dl[..hdist]);
    let mut rl: Vec<(u8, u8)> = Vec::new();
    let mut i = 0;
    while i < all.len() {
        let v = all[i];
        let mut run = 1;
        while i + run < all.len() && all[i + run] == v {
            run += 1;
        }
        if v == 0 && run >= 3 {
            let mut left = run;
            while left >= 11 {
                let take = left.min(138);
                rl.push((18, (take - 11) as u8));
                left -= take;
            }
            if left >= 3 {
                rl.push((17, (left - 3) as u8));
                left = 0;
            }
            for _ in 0..left {
                rl.push((0, 0));
            }
        } else if v != 0 && run >= 4 {
            rl.push((v, 0));
            let mut left = run - 1;
            while left >= 3 {
                let take = left.min(6);
                rl.push((16, (take - 3) as u8));
                left -= take;
            }
            for _ in 0..left {
                rl.push((v, 0));
            }
        } else {
            for _ in 0..run {
                rl.push((v, 0));
            }
        }
        i += run;
    }
    let mut cf = [0u32; 19];
    for r in &rl {
        cf[r.0 as usize] += 1;
    }
    let mut cl = [0u8; 19];
    build_lengths(&cf, 7, &mut cl);
    // zlib's inflate refuses an incomplete code-length code, which one used symbol alone
    // would be: give it a second, unused one
    let mut cl_used = cl.iter().filter(|&&l| l != 0).count();
    if cl_used < 2 {
        for l in cl.iter_mut() {
            *l = if *l != 0 {
                1
            } else {
                cl_used += 1;
                (cl_used - 1 < 2) as u8
            };
        }
    }
    let mut hclen = 19;
    while hclen > 4 && cl[CL_ORDER[hclen - 1] as usize] == 0 {
        hclen -= 1;
    }

    let (mut lc, mut dc, mut cc) = ([0u16; 286], [0u16; 30], [0u16; 19]);
    build_codes(&ll, &mut lc);
    build_codes(&dl, &mut dc);
    build_codes(&cl, &mut cc);

    // coded size in bits, against storing
    let mut coded: u64 = 3 + 5 + 5 + 4 + 3 * hclen as u64;
    for r in &rl {
        coded += cl[r.0 as usize] as u64
            + match r.0 {
                16 => 2,
                17 => 3,
                18 => 7,
                _ => 0,
            };
    }
    for s in syms {
        if s.dist == 0 {
            coded += ll[s.len as usize] as u64;
        } else {
            let (li, di) = (len_code(s.len), dist_code(s.dist as u32));
            coded += ll[257 + li] as u64 + LEN_EXTRA[li] as u64 + dl[di] as u64 + DIST_EXTRA[di] as u64;
        }
    }
    coded += ll[256] as u64;
    let raw_len = raw.len() as u64;
    let stored = (raw_len.div_ceil(65535) + (raw_len == 0) as u64) * 5 * 8 + raw_len * 8 + 7;

    if stored <= coded {
        write_stored(bits, out, raw, last);
        return;
    }

    bits.put(out, last as u32, 1);
    bits.put(out, 2, 2); // dynamic Huffman
    bits.put(out, (hlit - 257) as u32, 5);
    bits.put(out, (hdist - 1) as u32, 5);
    bits.put(out, (hclen - 4) as u32, 4);
    for &o in &CL_ORDER[..hclen] {
        bits.put(out, cl[o as usize] as u32, 3);
    }
    for r in &rl {
        bits.code(out, cc[r.0 as usize], cl[r.0 as usize]);
        match r.0 {
            16 => bits.put(out, r.1 as u32, 2),
            17 => bits.put(out, r.1 as u32, 3),
            18 => bits.put(out, r.1 as u32, 7),
            _ => {}
        }
    }
    for s in syms {
        if s.dist == 0 {
            bits.code(out, lc[s.len as usize], ll[s.len as usize]);
            continue;
        }
        let li = len_code(s.len);
        bits.code(out, lc[257 + li], ll[257 + li]);
        if LEN_EXTRA[li] != 0 {
            bits.put(out, (s.len - LEN_BASE[li]) as u32, LEN_EXTRA[li] as u32);
        }
        // (a distance of 32768 is kept in 16 bits as 32768)
        let dist = s.dist as u32;
        let di = dist_code(dist);
        bits.code(out, dc[di], dl[di]);
        if DIST_EXTRA[di] != 0 {
            bits.put(out, dist - DIST_BASE[di] as u32, DIST_EXTRA[di] as u32);
        }
    }
    bits.code(out, lc[256], ll[256]);
}

fn hash3(p: &[u8]) -> usize {
    (((p[0] as u32) << 10 ^ (p[1] as u32) << 5 ^ p[2] as u32) as usize) & (HASH_SIZE - 1)
}

/// `data` deflated onto `out`. With `last` false the part ends without a final block and
/// is followed by an empty stored one -- zlib's sync flush -- so it ends on a byte and the
/// next part's bytes simply follow it.
fn compress_into(out: &mut Vec<u8>, data: &[u8], level: i32, last: bool) {
    let mut bits = Bits::default();
    let size = data.len();
    if level <= 0 || size == 0 {
        // stored, the whole of it (an empty input is one empty stored block, which, not
        // final, is the sync flush itself)
        write_stored(&mut bits, out, data, last);
        return;
    }

    let max_chain = if level >= 9 {
        1024
    } else if level >= 6 {
        128
    } else if level >= 3 {
        32
    } else {
        8
    };
    let good_len: usize = if level >= 6 { 32 } else { 8 }; // stop looking past a match this long

    let mut head = vec![-1i32; HASH_SIZE];
    let mut prev = vec![-1i32; WINDOW];

    fn insert(data: &[u8], head: &mut [i32], prev: &mut [i32], pos: usize) {
        if pos + MIN_MATCH > data.len() {
            return;
        }
        let h = hash3(&data[pos..]);
        prev[pos & (WINDOW - 1)] = head[h];
        head[h] = pos as i32;
    }
    // the longest match at `pos` (0 for none) and how far back it is
    let longest = |head: &[i32], prev: &[i32], pos: usize| -> (usize, usize) {
        let (mut best, mut best_dist) = (0usize, 0usize);
        if pos + MIN_MATCH > size {
            return (0, 0);
        }
        let max_len = MAX_MATCH.min(size - pos);
        let mut cand = head[hash3(&data[pos..])];
        let mut chain = max_chain;
        while cand >= 0 && chain > 0 {
            chain -= 1;
            let c = cand as usize;
            if pos - c > WINDOW {
                break;
            }
            if data[c + best] == data[pos + best] && data[c] == data[pos] {
                let mut l = 0;
                while l < max_len && data[c + l] == data[pos + l] {
                    l += 1;
                }
                if l > best {
                    best = l;
                    best_dist = pos - c;
                    if l >= max_len || l >= good_len * 8 {
                        break;
                    }
                }
            }
            let nxt = prev[c & (WINDOW - 1)];
            if nxt >= cand {
                break; // wrapped into a newer position: the chain is stale
            }
            cand = nxt;
        }
        (if best >= MIN_MATCH { best } else { 0 }, best_dist)
    };

    let mut syms: Vec<Sym> = Vec::with_capacity(BLOCK_SYMBOLS + 2);
    let mut block_start = 0;
    let mut pos = 0;
    while pos < size {
        let (len, dist) = longest(&head, &prev, pos);
        if len >= MIN_MATCH {
            // one step of lazy matching: a longer match one byte on wins
            insert(data, &mut head, &mut prev, pos);
            let (len2, dist2) = if len < good_len && pos + 1 < size { longest(&head, &prev, pos + 1) } else { (0, 0) };
            if len2 > len {
                syms.push(Sym { len: data[pos] as u16, dist: 0 });
                pos += 1;
                syms.push(Sym { len: len2 as u16, dist: dist2 as u16 });
                for k in 0..len2 {
                    insert(data, &mut head, &mut prev, pos + k);
                }
                pos += len2;
            } else {
                syms.push(Sym { len: len as u16, dist: dist as u16 });
                for k in 1..len {
                    insert(data, &mut head, &mut prev, pos + k);
                }
                pos += len;
            }
        } else {
            insert(data, &mut head, &mut prev, pos);
            syms.push(Sym { len: data[pos] as u16, dist: 0 });
            pos += 1;
        }

        if syms.len() >= BLOCK_SYMBOLS || pos >= size {
            write_block(&mut bits, out, &syms, &data[block_start..pos], last && pos >= size);
            syms.clear();
            block_start = pos;
        }
    }
    if !last {
        // the sync flush: an empty stored block, not final
        bits.put(out, 0, 1);
        bits.put(out, 0, 2);
        bits.align(out);
        out.extend_from_slice(&[0x00, 0x00, 0xFF, 0xFF]);
    }
    bits.align(out);
}

/// Raw deflate (no header): what a zip entry stores. `level` trades time for size: 1
/// looks at few earlier matches, 9 at many; 0 stores.
pub fn compress(data: &[u8], level: i32) -> Vec<u8> {
    let mut out = Vec::new();
    compress_into(&mut out, data, level, true);
    out
}

/// One part of a deflate stream given a part at a time, for input too big to hold whole.
/// The parts' outputs, one after another, are a single raw deflate stream; only the part
/// with `last` set ends it. Each part is compressed on its own.
pub fn compress_part(data: &[u8], level: i32, last: bool) -> Vec<u8> {
    let mut out = Vec::new();
    compress_into(&mut out, data, level, last);
    out
}

/// zlib's framing around it -- the 2-byte header and the Adler-32 of the data: what a
/// PNG's IDAT holds.
pub fn zlib_compress(data: &[u8], level: i32) -> Vec<u8> {
    // CMF: deflate, 32 KB window. FLG: the level's hint, and the check bits that make
    // CMF*256+FLG a multiple of 31.
    let cmf = 0x78u32;
    let hint: u32 = if level <= 1 {
        0
    } else if level <= 5 {
        1
    } else if level == 6 {
        2
    } else {
        3
    };
    let mut flg = hint << 6;
    flg += (31 - (cmf * 256 + flg) % 31) % 31;
    let mut out = vec![cmf as u8, flg as u8];
    compress_into(&mut out, data, level, true);
    out.extend_from_slice(&adler32(data, 1).to_be_bytes());
    out
}

/// Adler-32, carried on from `seed` (1 to start).
pub fn adler32(data: &[u8], seed: u32) -> u32 {
    let (mut a, mut b) = (seed & 0xFFFF, seed >> 16);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}
