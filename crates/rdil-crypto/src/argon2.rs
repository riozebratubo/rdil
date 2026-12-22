//! Argon2id, RFC 9106, version 0x13 (DIL's dil_crypto_argon2.cpp).
//!
//! Lanes are computed one after another rather than on threads: within a slice the lanes'
//! segments do not depend on each other, so the order does not change the result.

use crate::blake2b::Blake2b;
use crate::util::{wipe, wipe_words};

const VERSION: u32 = 0x13;
const TYPE_ID: u32 = 2;
const SYNC_POINTS: u32 = 4;
const BLOCK_WORDS: usize = 128; // 1024 bytes
const ADDR_IN_BLOCK: u32 = 128;

#[derive(Clone, Copy)]
struct Block([u64; BLOCK_WORDS]);

impl Block {
    const ZERO: Block = Block([0; BLOCK_WORDS]);
}

/// The cost parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Argon2Params {
    /// passes
    pub t_cost: u32,
    /// memory, KiB (64 MiB)
    pub m_cost_kib: u32,
    /// lanes; computed one after another
    pub parallelism: u32,
}

impl Default for Argon2Params {
    fn default() -> Self {
        Argon2Params { t_cost: 3, m_cost_kib: 65536, parallelism: 1 }
    }
}

#[inline(always)]
fn blamka(x: u64, y: u64) -> u64 {
    let m = 0xffff_ffffu64;
    x.wrapping_add(y).wrapping_add(2u64.wrapping_mul((x & m).wrapping_mul(y & m)))
}

#[inline(always)]
fn gb(v: &mut [u64; BLOCK_WORDS], a: usize, b: usize, c: usize, d: usize) {
    v[a] = blamka(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = blamka(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = blamka(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = blamka(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

#[inline(always)]
fn round(v: &mut [u64; BLOCK_WORDS], i: [usize; 16]) {
    gb(v, i[0], i[4], i[8], i[12]);
    gb(v, i[1], i[5], i[9], i[13]);
    gb(v, i[2], i[6], i[10], i[14]);
    gb(v, i[3], i[7], i[11], i[15]);
    gb(v, i[0], i[5], i[10], i[15]);
    gb(v, i[1], i[6], i[11], i[12]);
    gb(v, i[2], i[7], i[8], i[13]);
    gb(v, i[3], i[4], i[9], i[14]);
}

/// G(prev, ref), XORed into what `next` held when `with_xor`.
fn fill_block(prev: &Block, rf: &Block, next: &mut Block, with_xor: bool) {
    let mut r = Block::ZERO;
    for i in 0..BLOCK_WORDS {
        r.0[i] = rf.0[i] ^ prev.0[i];
    }
    let mut tmp = r;
    if with_xor {
        for i in 0..BLOCK_WORDS {
            tmp.0[i] ^= next.0[i];
        }
    }
    for i in 0..8 {
        let q = 16 * i;
        round(&mut r.0, std::array::from_fn(|k| q + k));
    }
    for i in 0..8 {
        let q = 2 * i;
        round(&mut r.0, [q, q + 1, q + 16, q + 17, q + 32, q + 33, q + 48, q + 49, q + 64, q + 65, q + 80, q + 81, q + 96, q + 97, q + 112, q + 113]);
    }
    for i in 0..BLOCK_WORDS {
        next.0[i] = tmp.0[i] ^ r.0[i];
    }
    wipe_words(&mut r.0);
    wipe_words(&mut tmp.0);
}

/// H': a hash of any length out of BLAKE2b.
fn hprime(out: &mut [u8], input: &[u8]) {
    let out_len = out.len() as u32;
    if out_len <= 64 {
        let mut s = Blake2b::new(out.len(), &[]);
        s.update_le32(out_len);
        s.update(input);
        s.finish(out);
        return;
    }
    let mut v = [0u8; 64];
    let mut s = Blake2b::new(64, &[]);
    s.update_le32(out_len);
    s.update(input);
    s.finish(&mut v);
    out[..32].copy_from_slice(&v[..32]);
    let mut o = 32;
    let mut left = out_len - 32;
    while left > 64 {
        let mut s = Blake2b::new(64, &[]);
        s.update(&v);
        s.finish(&mut v);
        out[o..o + 32].copy_from_slice(&v[..32]);
        o += 32;
        left -= 32;
    }
    let mut s = Blake2b::new(left as usize, &[]);
    s.update(&v);
    s.finish(&mut out[o..]);
    wipe(&mut v);
}

fn block_from_bytes(b: &mut Block, p: &[u8]) {
    for (i, w) in b.0.iter_mut().enumerate() {
        *w = u64::from_le_bytes(p[8 * i..8 * i + 8].try_into().expect("8 bytes"));
    }
}

fn block_to_bytes(p: &mut [u8], b: &Block) {
    for (i, w) in b.0.iter().enumerate() {
        p[8 * i..8 * i + 8].copy_from_slice(&w.to_le_bytes());
    }
}

struct Instance {
    memory: Vec<Block>,
    passes: u32,
    lanes: u32,
    lane_length: u32,
    segment_length: u32,
    memory_blocks: u32,
}

fn next_addresses(address: &mut Block, input: &mut Block, zero: &Block) {
    input.0[6] += 1;
    let mut a = *address;
    fill_block(zero, input, &mut a, false);
    let a2 = a;
    fill_block(zero, &a2, &mut a, false);
    *address = a;
}

fn index_alpha(inst: &Instance, pass: u32, slice: u32, index: u32, pseudo_rand: u32, same_lane: bool) -> u32 {
    let area: u32 = if pass == 0 {
        if slice == 0 {
            index.wrapping_sub(1)
        } else if same_lane {
            (slice * inst.segment_length + index).wrapping_sub(1)
        } else {
            (slice * inst.segment_length).wrapping_add(if index == 0 { u32::MAX } else { 0 })
        }
    } else if same_lane {
        (inst.lane_length - inst.segment_length + index).wrapping_sub(1)
    } else {
        (inst.lane_length - inst.segment_length).wrapping_add(if index == 0 { u32::MAX } else { 0 })
    };
    let mut rel = pseudo_rand as u64;
    rel = (rel * rel) >> 32;
    rel = (area as u64).wrapping_sub(1).wrapping_sub(((area as u64) * rel) >> 32);
    let start: u64 = if pass != 0 && slice != SYNC_POINTS - 1 { ((slice + 1) * inst.segment_length) as u64 } else { 0 };
    ((start.wrapping_add(rel)) % inst.lane_length as u64) as u32
}

#[allow(clippy::explicit_counter_loop)] // curr and prev walk as RFC 9106's reference code has them
fn fill_segment(inst: &mut Instance, pass: u32, lane: u32, slice: u32) {
    let independent = pass == 0 && slice < SYNC_POINTS / 2;
    let zero = Block::ZERO;
    let mut input = Block::ZERO;
    let mut address = Block::ZERO;
    if independent {
        input.0[0] = pass as u64;
        input.0[1] = lane as u64;
        input.0[2] = slice as u64;
        input.0[3] = inst.memory_blocks as u64;
        input.0[4] = inst.passes as u64;
        input.0[5] = TYPE_ID as u64;
    }
    let mut starting = 0;
    if pass == 0 && slice == 0 {
        starting = 2;
        if independent {
            next_addresses(&mut address, &mut input, &zero);
        }
    }
    let mut curr = lane * inst.lane_length + slice * inst.segment_length + starting;
    let mut prev = if curr.is_multiple_of(inst.lane_length) { curr + inst.lane_length - 1 } else { curr - 1 };
    for i in starting..inst.segment_length {
        if curr % inst.lane_length == 1 {
            prev = curr - 1;
        }
        let pseudo: u64 = if independent {
            if i % ADDR_IN_BLOCK == 0 {
                next_addresses(&mut address, &mut input, &zero);
            }
            address.0[(i % ADDR_IN_BLOCK) as usize]
        } else {
            inst.memory[prev as usize].0[0]
        };
        let mut ref_lane = ((pseudo >> 32) % inst.lanes as u64) as u32;
        if pass == 0 && slice == 0 {
            ref_lane = lane;
        }
        let ref_index = index_alpha(inst, pass, slice, i, (pseudo & 0xffff_ffff) as u32, ref_lane == lane);
        let ri = inst.lane_length as usize * ref_lane as usize + ref_index as usize;
        let (pv, rf) = (inst.memory[prev as usize], inst.memory[ri]);
        fill_block(&pv, &rf, &mut inst.memory[curr as usize], pass != 0);
        curr += 1;
        prev += 1;
    }
    if independent {
        wipe_words(&mut input.0);
        wipe_words(&mut address.0);
    }
}

/// Argon2id(password, salt) -> `out_len` bytes. `secret` and `ad` are RFC 9106's optional
/// K and X. Empty on invalid parameters (salt under 8 bytes, m_cost under 8 * parallelism,
/// ...) or when the memory could not be had.
pub fn argon2id(password: &[u8], salt: &[u8], p: &Argon2Params, out_len: usize, secret: &[u8], ad: &[u8]) -> Vec<u8> {
    if out_len < 4 || out_len as u64 > 0xffff_ffff || salt.len() < 8 || p.t_cost < 1 || p.parallelism < 1 || p.parallelism > 0xff_ffff || (p.m_cost_kib as u64) < 8 * p.parallelism as u64 {
        return Vec::new();
    }
    // H0
    let mut h0 = [0u8; 72];
    let mut s = Blake2b::new(64, &[]);
    for v in [p.parallelism, out_len as u32, p.m_cost_kib, p.t_cost, VERSION, TYPE_ID] {
        s.update_le32(v);
    }
    for part in [password, salt, secret, ad] {
        s.update_le32(part.len() as u32);
        s.update(part);
    }
    s.finish(&mut h0[..64]);

    let segment_length = p.m_cost_kib / (p.parallelism * SYNC_POINTS);
    let mut inst = Instance { memory: Vec::new(), passes: p.t_cost, lanes: p.parallelism, segment_length, memory_blocks: segment_length * p.parallelism * SYNC_POINTS, lane_length: segment_length * SYNC_POINTS };
    // a 32-bit build cannot hold 4 GiB or more: refused rather than wrapped
    let bytes = inst.memory_blocks as u64 * std::mem::size_of::<Block>() as u64;
    if bytes > isize::MAX as u64 || inst.memory.try_reserve_exact(inst.memory_blocks as usize).is_err() {
        wipe(&mut h0);
        return Vec::new();
    }
    inst.memory.resize(inst.memory_blocks as usize, Block::ZERO);

    // the first two blocks of every lane
    let mut bb = [0u8; 1024];
    for l in 0..inst.lanes {
        for k in 0..2u32 {
            h0[64..68].copy_from_slice(&k.to_le_bytes());
            h0[68..72].copy_from_slice(&l.to_le_bytes());
            hprime(&mut bb, &h0);
            block_from_bytes(&mut inst.memory[(l * inst.lane_length + k) as usize], &bb);
        }
    }
    for pass in 0..inst.passes {
        for slice in 0..SYNC_POINTS {
            for lane in 0..inst.lanes {
                fill_segment(&mut inst, pass, lane, slice);
            }
        }
    }
    // the last block of every lane, XORed together, hashed to the tag
    let mut last = inst.memory[(inst.lane_length - 1) as usize];
    for l in 1..inst.lanes {
        let b = &inst.memory[(l * inst.lane_length + inst.lane_length - 1) as usize];
        for i in 0..BLOCK_WORDS {
            last.0[i] ^= b.0[i];
        }
    }
    block_to_bytes(&mut bb, &last);
    let mut out = vec![0u8; out_len];
    hprime(&mut out, &bb);
    for b in inst.memory.iter_mut() {
        wipe_words(&mut b.0);
    }
    wipe(&mut bb);
    wipe_words(&mut last.0);
    wipe(&mut h0);
    out
}
