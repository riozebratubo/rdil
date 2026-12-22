//! The colour and blur tables recorded from DIL (tests/snapshots/values, its
//! values_snapshot.cpp): a rewrite of either side is held to them.
//!
//!   cargo test -p rdil-ui --test snapshots

use rdil_ui::builtins::{darker, lighter};
use rdil_ui::colorpick::{Hsl, Hsv, to_hsl, to_hsv};
use rdil_ui::input_mask::InputMask;
use rdil_ui::layer::MultiEffectDef;
use rdil_ui::validator::{DoubleValidator, IntValidator, Notation, State};
use rdil_ui::values::Color;
use std::fmt::Write;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/tests/snapshots/values/expected");

fn check(name: &str, got: &str) {
    let want = std::fs::read_to_string(format!("{ROOT}/{name}")).expect("an expected file");
    for (n, (w, g)) in want.lines().zip(got.lines()).enumerate() {
        assert_eq!(g, w, "{name}:{}", n + 1);
    }
    assert_eq!(got.lines().count(), want.lines().count(), "{name}: line count");
}

#[test]
fn lighter_and_darker_as_recorded() {
    let levels = [0u8, 1, 51, 127, 128, 200, 254, 255];
    let factors = [0.5f32, 0.99, 1.0, 1.01, 1.1, 1.25, 1.5, 2.0, 3.0, 10.0];
    let mut out = String::from("# r g b factor lighter darker (AABBGGRR)\n");
    for r in levels {
        for g in levels {
            for b in levels {
                for f in factors {
                    let c = Color::rgba(r, g, b, 0xC0);
                    writeln!(out, "{r} {g} {b} {f:.2} {:08x} {:08x}", lighter(c, f).v, darker(c, f).v).unwrap();
                }
            }
        }
    }
    check("lighter_darker.txt", &out);
}

#[test]
fn blur_radius_as_recorded() {
    let mut out = String::from("# blurMax amount multiplier radius (px at scale 1)\n");
    for max in [-1.0f32, 8.0, 16.0, 32.0, 64.0] {
        for mul in [0.0f32, 0.5, 1.0] {
            for i in 0..=40 {
                let m = MultiEffectDef { blur_max: max, blur_multiplier: mul, ..MultiEffectDef::default() };
                let amount = i as f32 / 40.0;
                writeln!(out, "{max} {amount:.3} {mul} {:.4}", m.blur_radius(amount, 1.0)).unwrap();
            }
        }
    }
    check("blur_radius.txt", &out);
}

/// Every string of up to three of these, then some longer ones (values_snapshot.cpp's).
fn number_inputs() -> Vec<String> {
    let mut all = vec![String::new()];
    let mut from = 0;
    for _ in 0..3 {
        let to = all.len();
        for i in from..to {
            for c in "0159-+.e".chars() {
                all.push(format!("{}{c}", all[i]));
            }
        }
        from = to;
    }
    let more = [
        "1000", "9999", "10000", "-100", "-101", "-1000", "+100", "100.0", "99.99", "99.999", "0.001", "1.5000", "-1.501", "1.5e2", "1.5e+2", "15e-1", "1e400", "2147483647", "2147483648", "-2147483648", "-2147483649", "99999999999999999999", "0005", "-0", "1-", "5+", "12-", "1,5", "1.234e1", " 1", "1 ", "e1", ".e1", "-.5", "+.5", "--1",
    ];
    all.extend(more.iter().map(|s| s.to_string()));
    all
}

fn wide(s: &str) -> Vec<u32> {
    s.chars().map(u32::from).collect()
}

fn narrow(s: &[u32]) -> String {
    s.iter().filter_map(|&c| char::from_u32(c)).collect()
}

#[test]
fn validators_as_recorded() {
    let ints = [(i32::MIN, i32::MAX), (0, 100), (-100, 100), (10, 20), (-20, -10), (5, 5), (-5, 1000), (100, 10)];
    let inf = f64::INFINITY;
    let doubles = [(-inf, inf, 1000, true), (0.0, 100.0, 2, false), (-1.5, 1.5, 3, false), (10.0, 20.0, 2, true), (-100.0, -10.0, 1, false), (0.0, 1000.0, 0, false), (-inf, inf, 2, false)];
    let letter = |s: State| match s {
        State::Invalid => '.',
        State::Intermediate => 'i',
        State::Acceptable => 'A',
    };
    let mut out = String::from("# text, then Int for 8 ranges and Double for 7: A acceptable, i intermediate, . invalid\n");
    for t in number_inputs() {
        write!(out, "'{t}' ").unwrap();
        for (bottom, top) in ints {
            out.push(letter(IntValidator { bottom, top }.validate(&wide(&t))));
        }
        out.push(' ');
        for (bottom, top, decimals, scientific) in doubles {
            let notation = if scientific { Notation::Scientific } else { Notation::Standard };
            out.push(letter(DoubleValidator { bottom, top, decimals, notation }.validate(&wide(&t))));
        }
        out.push('\n');
    }
    check("validators.txt", &out);
}

#[test]
fn input_masks_as_recorded() {
    let masks = ["000.000.000.000", "9999-99-99", "AA-99;_", ">AAA<aaa", "(999) 999-9999;0", "HH:HH", "Aaaaaaa", "9#D-XX", "\\A99-!nn", "[AA]-{99}"];
    let inputs = [
        "", "1", "192.168.1.1", "192168001001", "1.2.3.4", "1..2", "19910203", "1991-02-03", "1991--02", "1991-2-3", "-", "--", "ab12", "ab-12", "a1b2", "AbCdEf", "5551234567", "(555) 123-4567", "555)123", "( 5", "0a0b", "de:ad", "de::ad", "Joao", "1+2-ab", "A12xy", "_", "ab__", "1 2", "12345678901234567890", ".", "..1", "1.", "1.-", "x.y",
    ];
    let mut out = String::from("# mask | raw | cursor 0, middle, end: text@cursor or refused | lenient | complete\n");
    for m in masks {
        let mut mask = InputMask::default();
        assert!(mask.set(m), "{m}");
        for raw in inputs {
            let w = wide(raw);
            write!(out, "{m} | {raw} |").unwrap();
            for at in [0, w.len() / 2, w.len()] {
                match mask.format(&w, at as i32) {
                    Some((text, cursor)) => write!(out, " {}@{cursor}", narrow(&text)).unwrap(),
                    None => out.push_str(" refused"),
                }
            }
            let lenient = mask.format_lenient(&w);
            writeln!(out, " | {} | {}", narrow(&lenient), i32::from(mask.complete(&lenient))).unwrap();
        }
    }
    check("input_masks.txt", &out);
}

#[test]
fn picker_hsv_hsl_as_recorded() {
    let mut out = String::from("# h s x a: as HSL -> to_hsv, as HSV -> to_hsl\n");
    let steps = [0.0f32, 0.1, 0.25, 0.5, 0.75, 0.9, 1.0];
    for s in steps {
        for x in steps {
            let v = to_hsv(Hsl { h: 0.3, s, l: x, a: 0.5 });
            let l = to_hsl(Hsv { h: 0.3, s, v: x, a: 0.5 });
            writeln!(out, "{s:.2} {x:.2}: {:.4} {:.4} {:.4} {:.2} | {:.4} {:.4} {:.4} {:.2}", v.h, v.s, v.v, v.a, l.h, l.s, l.l, l.a).unwrap();
        }
    }
    check("picker_hsv_hsl.txt", &out);
}
