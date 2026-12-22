//! Raw DEFLATE (RFC 1951), the decompressor under the PNG decoder and under the archive
//! reader (dil_inflate.cpp).
//!
//! A table-driven Huffman decoder over a 64-bit bit buffer: a 9-bit table answers every
//! code up to 9 bits long in one lookup (nearly all of them), and the rest are found by
//! comparing against the canonical code ranges. Bits arrive least significant first, so a
//! Huffman code -- defined most significant first -- is bit-reversed before it is a table
//! index. Nothing is static, so it can run on several threads at once.
//!
//! [`inflate`] works on a whole buffer; [`inflate_to`] reads from any `Read` and hands the
//! output to a sink a megabyte at a time, keeping only the last 32 KB as the window -- a
//! member of many gigabytes in a zip (rdil-only, D95: an app's extract).

const FAST_BITS: u32 = 9;

/// Where the compressed bytes come from: a slice, or a reader through a buffer.
trait Source {
    fn byte(&mut self) -> Option<u8>;
    /// `n` bytes straight to `out` (a stored block's); false when there are fewer.
    fn copy(&mut self, n: usize, out: &mut Vec<u8>) -> bool;
}

struct Slice<'a> {
    data: &'a [u8],
    p: usize,
}

impl Source for Slice<'_> {
    #[inline]
    fn byte(&mut self) -> Option<u8> {
        let b = self.data.get(self.p).copied();
        self.p += b.is_some() as usize;
        b
    }
    fn copy(&mut self, n: usize, out: &mut Vec<u8>) -> bool {
        if self.data.len() - self.p < n {
            return false;
        }
        out.extend_from_slice(&self.data[self.p..self.p + n]);
        self.p += n;
        true
    }
}

struct Stream<'a> {
    r: &'a mut dyn std::io::Read,
    buf: Box<[u8]>,
    p: usize,
    n: usize,
    /// why the reader stopped, when it failed
    error: Option<std::io::Error>,
    ended: bool,
}

impl Stream<'_> {
    fn fill(&mut self) -> bool {
        if self.ended {
            return false;
        }
        loop {
            match self.r.read(&mut self.buf) {
                Ok(0) => {
                    self.ended = true;
                    return false;
                }
                Ok(n) => {
                    self.p = 0;
                    self.n = n;
                    return true;
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    self.error = Some(e);
                    self.ended = true;
                    return false;
                }
            }
        }
    }
}

impl Source for Stream<'_> {
    #[inline]
    fn byte(&mut self) -> Option<u8> {
        if self.p == self.n && !self.fill() {
            return None;
        }
        self.p += 1;
        Some(self.buf[self.p - 1])
    }
    fn copy(&mut self, mut n: usize, out: &mut Vec<u8>) -> bool {
        while n > 0 {
            if self.p == self.n && !self.fill() {
                return false;
            }
            let k = n.min(self.n - self.p);
            out.extend_from_slice(&self.buf[self.p..self.p + k]);
            self.p += k;
            n -= k;
        }
        true
    }
}

/// A 64-bit window over the input. Past the end it feeds zero bytes and counts them, so a
/// stream that really is cut short is told apart from one that merely ends inside the
/// window: see overrun().
struct Bits<S> {
    src: S,
    buf: u64,
    /// valid bits in buf
    cnt: i32,
    /// zero bytes made up past the end
    phantom: usize,
    /// ran so far past the end that nothing is left to decode
    dead: bool,
}

impl<S: Source> Bits<S> {
    /// Afterwards at least 56 bits are held, real or made up.
    fn refill(&mut self) {
        while self.cnt <= 56 {
            if let Some(b) = self.src.byte() {
                self.buf |= (b as u64) << self.cnt;
            } else {
                self.phantom += 1;
                if self.phantom > 16 {
                    self.dead = true;
                }
            }
            self.cnt += 8;
        }
    }

    fn take(&mut self, n: u32) -> u32 {
        let v = (self.buf & ((1u64 << n) - 1)) as u32;
        self.buf >>= n;
        self.cnt -= n as i32;
        v
    }

    /// True if the bits consumed so far include ones the input did not have.
    fn overrun(&self) -> bool {
        self.phantom * 8 > self.cnt as usize
    }
}

fn bit_reverse16(v: u32) -> u32 {
    (v as u16).reverse_bits() as u32
}

struct Huffman {
    /// (length << 9) | symbol for a code of at most FAST_BITS bits, indexed by the next
    /// FAST_BITS bits of input; 0 for one that is longer or invalid.
    fast: [u16; 1 << FAST_BITS],
    /// The canonical ranges, for the codes the fast table does not hold: one past the last
    /// code of that length, in 16 bits.
    max_code: [u32; 17],
    first_code: [u16; 16],
    first_symbol: [u16; 16],
    /// in canonical order
    symbols: [u16; 288],
}

impl Huffman {
    fn new() -> Self {
        Huffman { fast: [0; 1 << FAST_BITS], max_code: [0; 17], first_code: [0; 16], first_symbol: [0; 16], symbols: [0; 288] }
    }

    /// False for a set of lengths that cannot be a prefix code (too many codes for their
    /// lengths). An incomplete one is allowed -- a stream may use one distance code -- and
    /// simply fails if the data steps into the gap.
    fn build(&mut self, lengths: &[u8]) -> bool {
        let mut count = [0i32; 16];
        for &l in lengths {
            count[l as usize] += 1;
        }
        count[0] = 0;

        let mut left = 1i32;
        for &c in &count[1..] {
            left = (left << 1) - c;
            if left < 0 {
                return false;
            }
        }

        let (mut code, mut index) = (0u32, 0i32);
        for len in 1..16 {
            self.first_code[len] = code as u16;
            self.first_symbol[len] = index as u16;
            code += count[len] as u32;
            index += count[len];
            self.max_code[len] = code << (16 - len);
            code <<= 1;
        }
        self.max_code[16] = 0x10000;

        let mut next_sym = self.first_symbol;
        let mut next_code = self.first_code;
        self.fast = [0; 1 << FAST_BITS];
        for (i, &l) in lengths.iter().enumerate() {
            let len = l as usize;
            if len == 0 {
                continue;
            }
            self.symbols[next_sym[len] as usize] = i as u16;
            next_sym[len] += 1;
            let c = next_code[len] as u32;
            next_code[len] += 1;
            if len as u32 <= FAST_BITS {
                let rev = bit_reverse16(c) >> (16 - len);
                let mut j = rev;
                while j < (1 << FAST_BITS) {
                    self.fast[j as usize] = ((len << 9) | i) as u16;
                    j += 1 << len;
                }
            }
        }
        true
    }

    /// The next symbol, or None if the bits do not spell one.
    fn decode<S: Source>(&self, b: &mut Bits<S>) -> Option<usize> {
        let e = self.fast[(b.buf & ((1 << FAST_BITS) - 1)) as usize];
        if e != 0 {
            let len = (e >> 9) as u32;
            b.buf >>= len;
            b.cnt -= len as i32;
            return Some((e & 511) as usize);
        }
        let k = bit_reverse16((b.buf & 0xFFFF) as u32);
        let mut len = FAST_BITS as usize + 1;
        while len < 16 && k >= self.max_code[len] {
            len += 1;
        }
        if len >= 16 {
            return None;
        }
        let prefix = k >> (16 - len);
        if prefix < self.first_code[len] as u32 {
            return None;
        }
        let at = (prefix - self.first_code[len] as u32 + self.first_symbol[len] as u32) as usize;
        if at >= 288 {
            return None;
        }
        b.buf >>= len;
        b.cnt -= len as i32;
        Some(self.symbols[at] as usize)
    }
}

/// Where inflate_to()'s output goes: a part at a time; false stops it.
type Sink<'a> = &'a mut dyn FnMut(&[u8]) -> bool;

/// The output and its ceiling (0: none). With a sink, `v` is a window: when it is full,
/// all but its last 32 KB is handed on (`flushed` counts it).
struct Out<'a> {
    v: &'a mut Vec<u8>,
    max: usize,
    sink: Option<Sink<'a>>,
    flushed: usize,
    /// the sink said stop
    stopped: bool,
}

const WINDOW: usize = 32768;

impl Out<'_> {
    /// Room for `need` more bytes, or false if that is past the ceiling (or the sink said
    /// stop).
    fn room(&mut self, need: usize) -> bool {
        let n = self.v.len();
        if self.max != 0 && self.flushed + n + need > self.max {
            return false;
        }
        if n + need > self.v.capacity() && n > WINDOW && self.sink.is_some() {
            if !self.flush(n - WINDOW) {
                return false;
            }
            return true;
        }
        if n + need > self.v.capacity() {
            let mut want = (self.v.capacity() * 2).max(n + need);
            if self.max != 0 {
                want = want.min(self.max);
            }
            self.v.reserve_exact(want - n);
        }
        true
    }

    /// The first `k` bytes handed to the sink and dropped.
    fn flush(&mut self, k: usize) -> bool {
        if let Some(sink) = self.sink.as_mut()
            && !sink(&self.v[..k])
        {
            self.stopped = true;
            return false;
        }
        self.v.drain(..k);
        self.flushed += k;
        true
    }
}

const LENGTH_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LENGTH_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn fixed_tables(lit: &mut Huffman, dist: &mut Huffman) -> bool {
    let mut lengths = [0u8; 288];
    lengths[..144].fill(8);
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    lengths[280..].fill(8);
    lit.build(&lengths) && dist.build(&[5u8; 30])
}

fn dynamic_tables<S: Source>(input: &mut Bits<S>, lit: &mut Huffman, dist: &mut Huffman) -> bool {
    input.refill();
    let hlit = input.take(5) as usize + 257;
    let hdist = input.take(5) as usize + 1;
    let hclen = input.take(4) as usize + 4;
    if hlit > 286 || hdist > 30 {
        return false;
    }

    // The code-length alphabet's own lengths, in the order the format stores them.
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut clen = [0u8; 19];
    for &o in &ORDER[..hclen] {
        input.refill();
        clen[o] = input.take(3) as u8;
    }

    let mut code_lengths = Huffman::new();
    if !code_lengths.build(&clen) {
        return false;
    }

    let mut lengths = [0u8; 286 + 30];
    let mut n = 0;
    while n < hlit + hdist {
        input.refill();
        if input.dead {
            return false;
        }
        let Some(sym) = code_lengths.decode(input) else { return false };
        if sym < 16 {
            lengths[n] = sym as u8;
            n += 1;
            continue;
        }
        let (repeat, value) = match sym {
            16 => {
                if n == 0 {
                    return false;
                }
                (3 + input.take(2) as usize, lengths[n - 1])
            }
            17 => (3 + input.take(3) as usize, 0),
            _ => (11 + input.take(7) as usize, 0),
        };
        if n + repeat > hlit + hdist {
            return false;
        }
        lengths[n..n + repeat].fill(value);
        n += repeat;
    }

    // A block that cannot end is not a block.
    if lengths[256] == 0 {
        return false;
    }
    lit.build(&lengths[..hlit]) && dist.build(&lengths[hlit..hlit + hdist])
}

/// The symbols of one Huffman-coded block, up to its end-of-block code.
fn inflate_block<S: Source>(input: &mut Bits<S>, out: &mut Out, lit: &Huffman, dist: &Huffman) -> bool {
    loop {
        // Two codes and both their extra bits come to at most 48, which is inside what one
        // refill guarantees.
        input.refill();
        if input.dead {
            return false;
        }
        let Some(mut sym) = lit.decode(input) else { return false };
        if sym < 256 {
            if !out.room(1) {
                return false;
            }
            out.v.push(sym as u8);
            continue;
        }
        if sym == 256 {
            return true;
        }
        sym -= 257;
        if sym >= 29 {
            return false;
        }
        let length = LENGTH_BASE[sym] as usize + input.take(LENGTH_EXTRA[sym] as u32) as usize;
        let Some(ds) = dist.decode(input).filter(|&d| d < 30) else { return false };
        let back = DIST_BASE[ds] as usize + input.take(DIST_EXTRA[ds] as u32) as usize;
        // (room first: it may hand all but the window on)
        if !out.room(length) {
            return false;
        }
        let n = out.v.len();
        if back > n {
            return false;
        }
        let from = n - back;
        if back >= length {
            out.v.extend_from_within(from..from + length);
        } else if back == 1 {
            let b = out.v[from];
            out.v.resize(n + length, b);
        } else {
            // Overlapping: the output repeats with period `back`. Copied in whole periods
            // rather than byte by byte (review 2026-11-20c): each piece doubles.
            let mut done = 0;
            while done < length {
                let k = (length - done).min(done + back);
                out.v.extend_from_within(from..from + k);
                done += k;
            }
        }
    }
}

/// Every block of the stream, to its last; false for a stream that is malformed, cut
/// short, over the ceiling, or stopped by the sink.
fn blocks<S: Source>(input: &mut Bits<S>, o: &mut Out) -> bool {
    loop {
        input.refill();
        let last = input.take(1);
        let ty = input.take(2);
        if input.dead {
            return false;
        }
        match ty {
            0 => {
                // Stored: to a byte boundary, a length and its complement, then the bytes.
                input.take((input.cnt & 7) as u32);
                input.refill();
                let len = input.take(16);
                let nlen = input.take(16);
                if len != (!nlen & 0xFFFF) {
                    return false;
                }
                if !o.room(len as usize) {
                    return false;
                }
                let mut left = len as usize;
                while left > 0 && input.cnt >= 8 {
                    // what the window already holds
                    let b = input.take(8) as u8;
                    o.v.push(b);
                    left -= 1;
                }
                if left > 0 && (input.phantom > 0 || !input.src.copy(left, o.v)) {
                    return false;
                }
            }
            1 | 2 => {
                let (mut lit, mut dist) = (Box::new(Huffman::new()), Box::new(Huffman::new()));
                let ok = if ty == 1 { fixed_tables(&mut lit, &mut dist) } else { dynamic_tables(input, &mut lit, &mut dist) };
                if !ok || !inflate_block(input, o, &lit, &dist) {
                    return false;
                }
            }
            _ => return false,
        }
        if last != 0 {
            return !input.overrun();
        }
    }
}

/// Inflates the deflate stream `data` into `out`, which is cleared first. (A zlib stream is
/// a two-byte header, a deflate stream and an Adler-32: hand this the part in the middle.)
///
/// `size_hint` is what the output is expected to come to, when the caller knows, and is
/// reserved in one go. `max_out`, when it is not 0, is a ceiling: a stream that would
/// inflate to more fails instead of growing.
///
/// None for a stream that is malformed, truncated, or over `max_out`; otherwise how many
/// input bytes the stream took.
pub fn inflate(data: &[u8], out: &mut Vec<u8>, size_hint: usize, max_out: usize) -> Option<usize> {
    out.clear();
    let mut input = Bits { src: Slice { data, p: 0 }, buf: 0, cnt: 0, phantom: 0, dead: false };

    // Room for what the caller expects, but never more than a stream this long can hold:
    // deflate cannot beat 1032 to 1, and a size taken from a file's own header is not to be
    // believed. No hint: start near what deflate typically gives back (about 4 to 1).
    let possible = data.len() * 1032 + 64;
    let mut first = if size_hint != 0 { size_hint } else { data.len() * 4 + 4096 };
    first = first.min(possible);
    if max_out != 0 {
        first = first.min(max_out);
    }
    out.reserve_exact(first);
    let mut o = Out { v: out, max: max_out, sink: None, flushed: 0, stopped: false };
    if !blocks(&mut input, &mut o) {
        return None;
    }
    // whole bytes read but not used
    let held = (input.cnt as usize / 8).saturating_sub(input.phantom);
    Some(input.src.p - held)
}

/// Why inflate_to() stopped short.
#[derive(Debug)]
pub enum InflateError {
    /// malformed, cut short, or past the ceiling
    Damaged,
    /// the sink said stop
    Stopped,
    /// the reader failed
    Read(std::io::Error),
}

/// Inflates the deflate stream `src` gives -- read through a buffer, and no further than the
/// stream's end plus that buffer, so hand it a reader limited to the stream (`Read::take`) --
/// handing the output to `sink` a part at a time (up to a megabyte), in order. `max_out`,
/// when it is not 0, is a ceiling as inflate()'s. How many bytes it came to.
pub fn inflate_to(src: &mut dyn std::io::Read, sink: &mut dyn FnMut(&[u8]) -> bool, max_out: u64) -> Result<u64, InflateError> {
    const PART: usize = 1 << 20;
    let mut input = Bits { src: Stream { r: src, buf: vec![0u8; 64 << 10].into_boxed_slice(), p: 0, n: 0, error: None, ended: false }, buf: 0, cnt: 0, phantom: 0, dead: false };
    let mut v = Vec::with_capacity(PART + WINDOW + 65536);
    let max = usize::try_from(max_out).unwrap_or(0);
    let mut o = Out { v: &mut v, max, sink: Some(sink), flushed: 0, stopped: false };
    let ok = blocks(&mut input, &mut o);
    if o.stopped {
        return Err(InflateError::Stopped);
    }
    if let Some(e) = input.src.error.take() {
        return Err(InflateError::Read(e));
    }
    if !ok {
        return Err(InflateError::Damaged);
    }
    let n = o.v.len();
    if n > 0 && !o.flush(n) {
        return Err(InflateError::Stopped);
    }
    Ok(o.flushed as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_as_whole() {
        // something that repeats, far apart and near, past several flushes
        let mut data = Vec::new();
        let mut x = 1u32;
        while data.len() < (3 << 20) + 12345 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12345);
            if x % 7 == 0 && data.len() > 40000 {
                let from = data.len() - 30000 - (x as usize % 2000);
                for k in 0..300 {
                    data.push(data[from + k]);
                }
            } else {
                data.push((x >> 24) as u8 % 16 + b'a');
            }
        }
        for level in [0, 1, 6] {
            let packed = crate::deflate::compress(&data, level);
            let mut whole = Vec::new();
            assert_eq!(inflate(&packed, &mut whole, 0, 0), Some(packed.len()));
            assert_eq!(whole, data);
            let mut got = Vec::new();
            let mut parts = 0;
            let n = inflate_to(&mut &packed[..], &mut |p: &[u8]| {
                parts += 1;
                got.extend_from_slice(p);
                true
            }, 0)
            .unwrap();
            assert_eq!(n as usize, data.len());
            assert!(got == data, "level {level}");
            assert!(parts > 2);
        }
        let packed = crate::deflate::compress(&data, 1);
        assert!(matches!(inflate_to(&mut &packed[..], &mut |_: &[u8]| false, 0), Err(InflateError::Stopped)));
        assert!(matches!(inflate_to(&mut &packed[..packed.len() / 2], &mut |_: &[u8]| true, 0), Err(InflateError::Damaged)));
        assert!(matches!(inflate_to(&mut &packed[..], &mut |_: &[u8]| true, 1000), Err(InflateError::Damaged)));
    }
}
