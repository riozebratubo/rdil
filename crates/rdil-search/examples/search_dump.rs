//! rdil's side of the search parity check (tools/search-parity/run.ps1): the same lines as
//! search_dump.cpp, by rdil-search. The two make the same corpus from the same generator, so
//! change them together.

use rdil_search::{Name, Options, find, letter_mask, score};
use std::io::Write;

struct Rng(u32);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (self.0 >> 16) as usize % n
    }
    fn weight(&mut self, n: usize) -> i32 {
        self.below(n) as i32
    }
    fn flag(&mut self) -> bool {
        self.below(2) != 0
    }
}

struct Made {
    text: Vec<u16>,
    starts: Vec<bool>,
    dot: usize,
    mask: u64,
}

impl Name for Made {
    type Unit = u16;
    fn size(&self) -> usize {
        self.text.len()
    }
    fn at(&self, i: usize) -> u16 {
        self.text[i]
    }
    fn word_start(&self, i: usize) -> bool {
        self.starts[i]
    }
    fn stem(&self) -> usize {
        self.dot
    }
    fn letters(&self) -> u64 {
        self.mask
    }
}

const STAR: u16 = b'*' as u16;
const ANY: u16 = b'?' as u16;
const SPACE: u16 = b' ' as u16;
const DOT: u16 = b'.' as u16;

/// Few letters, so that needles match by chance too.
const UNITS: [u16; 17] = {
    let ascii = b"abcdeab12  -.*?";
    let mut u = [0; 17];
    let mut i = 0;
    while i < ascii.len() {
        u[i] = ascii[i] as u16;
        i += 1;
    }
    u[15] = 0xE9;
    u[16] = 0x65E5;
    u
};

fn make_name(r: &mut Rng) -> Made {
    let kind = r.below(40);
    let len = match kind {
        0 => 0,
        1 => 480 + r.below(80),
        _ => 1 + r.below(if kind < 10 { 60 } else { 16 }),
    };
    let text: Vec<u16> = (0..len).map(|_| UNITS[r.below(UNITS.len())]).collect();
    let starts = (0..len).map(|i| i == 0 || text[i - 1] == SPACE || r.below(6) == 0).collect();
    let dot = (1..len).rev().find(|&i| text[i] == DOT).unwrap_or(len);
    let mask = letter_mask(&text);
    Made { text, starts, dot, mask }
}

fn make_needle(r: &mut Rng, name: &Made) -> Vec<u16> {
    let mut t = Vec::new();
    let len = name.text.len();
    let kind = if len > 0 { r.below(8) } else { 7 };
    match kind {
        // a piece of it
        0 | 1 => {
            let from = r.below(len);
            let n = 1 + r.below((len - from).min(12));
            t.extend_from_slice(&name.text[from..from + n]);
        }
        // all of it, or all but its extension
        2 => t.extend_from_slice(&name.text[..if r.flag() { len } else { name.dot }]),
        // its letters, some skipped
        3 | 4 => {
            let keep = 1 + r.below(5);
            for &u in &name.text {
                if r.below(6) < keep && t.len() < 300 {
                    t.push(u);
                }
            }
        }
        // pieces of it, a space between
        5 => {
            for _ in 0..1 + r.below(4) {
                let from = r.below(len);
                let n = 1 + r.below((len - from).min(4));
                t.extend_from_slice(&name.text[from..from + n]);
                t.push(SPACE);
            }
            if r.flag() {
                t.pop();
            }
        }
        // a pattern of it
        6 => {
            let mut i = 0;
            while i < len {
                match r.below(8) {
                    0 => t.push(ANY),
                    1 => {
                        t.push(STAR);
                        i += r.below(5);
                    }
                    _ => t.push(name.text[i]),
                }
                i += 1;
            }
        }
        _ => {
            for _ in 0..r.below(6) {
                t.push(UNITS[r.below(UNITS.len())]);
            }
        }
    }
    t
}

/// Both given sets as they are most of the time; else one with its rules and weights moved.
fn make_options(r: &mut Rng) -> Options {
    let o = if r.flag() { Options::files() } else { Options::launcher() };
    if r.below(3) != 0 {
        return o;
    }
    // (the fields are worked out in the order written: the C++ side's)
    Options {
        wildcards: r.flag(),
        words_any_order: r.flag(),
        one_letter_at_word: r.flag(),
        stem: r.flag(),
        letter_mask: r.flag(),
        empty_score: r.weight(4),
        held: 5000 + r.weight(6000),
        at_start: r.weight(3000),
        whole: r.weight(3000),
        at_word: r.weight(2) * r.weight(2000),
        ends_word: r.weight(2) * r.weight(400),
        place_cost: r.weight(8),
        place_most: r.weight(300),
        rest_most: r.weight(400),
        pattern: 1 + r.weight(2000),
        pattern_len_most: r.weight(600),
        words_floor: 5000 + r.weight(6000),
        words_step: 1 + r.weight(80),
        words_span: r.weight(120),
        letter: r.weight(20),
        letter_at_word: r.weight(30),
        letter_beside: r.weight(40),
        letter_first: r.weight(20),
        gap_cost: r.weight(5),
        lead_cost: r.weight(5),
        lead_most: r.weight(40),
        strict_len: r.weight(5),
        order_add: r.weight(300),
        order_rest_most: r.weight(2) * r.weight(150),
        order_rest_div: 1 + r.weight(6),
        order_bounded: r.flag(),
        order_least: 1 + r.weight(10),
        order_most: 50 + r.weight(9000),
        first_way_past: r.weight(2) * r.weight(60),
        ..o
    }
}

fn put(hits: &[usize]) -> String {
    hits.iter().map(|h| format!(" {h}")).collect()
}

fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    let count: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(200_000);
    let mut r = Rng(args.next().and_then(|a| a.parse().ok()).unwrap_or(1));
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for i in 0..count {
        let name = make_name(&mut r);
        let needle = make_needle(&mut r, &name);
        let o = make_options(&mut r);
        let (mut hits, mut found, mut at) = (Vec::new(), Vec::new(), 99999);
        let a = score(&name, &needle, true, &o, None);
        let b = score(&name, &needle, false, &o, None);
        let c = score(&name, &needle, true, &o, Some(&mut hits));
        let d = find(&name, &needle, true, &o, Some(&mut at), Some(&mut found));
        let e = find(&name, &needle, false, &o, None, None);
        writeln!(out, "{i} {:016x}\tscore {a} {b} {c}\thits{}\tfind {d} {e} {at}{}", name.mask, put(&hits), put(&found))?;
    }
    out.flush()
}
