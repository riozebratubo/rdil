//! An app's tst_ocr.cpp, the engine's part (its text picking is the app's): pictures
//! drawn with GDI, ClearType as on a screen, read by rdil-ocr over the Tesseract this
//! crate's build made and DIL's tessdata (eng, por).

#![cfg(windows)]

use rdil_ocr::{Engine, Format, Image, Line, Options};
use rdil_sys::gdi_text::{Text, picture};

const USER_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_.-/@";
const NAME_FORBIDDEN: &str = "\\/:*?\"<>|";

fn t<'a>(s: &'a str, px: i32, x: i32, y: i32) -> Text<'a> {
    Text { s, px, x, y, font: "Segoe UI", weight: 400 }
}

fn language(model: &str) -> Options {
    Options { model: model.into(), ..Default::default() }
}

fn username() -> Options {
    Options { dictionaries: false, whitelist: USER_CHARS.into(), count_underscores: true, ..Default::default() }
}

fn read_with(o: &Options, px: &[u8], w: i32, h: i32) -> Vec<Line> {
    let mut eng = Engine::new();
    eng.open(o).unwrap_or_else(|e| panic!("{e}"));
    eng.read(&Image { pixels: px, width: w, height: h, stride: w * 4, format: Format::Bgra }).unwrap()
}

fn read_on(eng: &mut Engine, text: Text, w: i32, h: i32) -> String {
    let px = picture(w, h, &[text], false);
    let lines = eng.read(&Image { pixels: &px, width: w, height: h, stride: w * 4, format: Format::Bgra }).unwrap();
    lines.iter().max_by(|a, b| a.height.total_cmp(&b.height)).map_or_else(|| "<nothing>".to_string(), |l| l.text.clone())
}

#[test]
fn models_are_there() {
    assert!(rdil_ocr::available());
    let m = rdil_ocr::models();
    assert!(m.iter().any(|s| s == "eng") && m.iter().any(|s| s == "por"), "{m:?} in {}", rdil_ocr::data_dir());
}

#[test]
fn a_title_over_small_print_reads_line_by_line_with_heights() {
    let (w, h) = (700, 260);
    let px = picture(w, h, &[t("Morning Roast", 56, 20, 10), t("Ethiopia, washed, light. Twelve minutes at", 18, 20, 100), t("two hundred and ten degrees, then a rest.", 18, 20, 130), t("Notes taken on the first crack.", 18, 20, 170)], false);
    let lines = read_with(&language("eng"), &px, w, h);
    assert_eq!(lines.len(), 4, "{lines:#?}");
    assert_eq!(lines[0].text, "Morning Roast");
    assert_eq!(lines[3].text, "Notes taken on the first crack.");
    // the title's row height is the tallest by far
    assert!(lines[0].height > lines[1].height * 2.0, "{} vs {}", lines[0].height, lines[1].height);
    assert!(lines[0].confidence > 80.0);
    assert_eq!(lines[0].words.len(), 2);
    assert!(lines[0].bbox.y < lines[1].bbox.y);
}

#[test]
fn light_on_dark() {
    let (w, h) = (500, 120);
    let px = picture(w, h, &[t("Night Mode", 48, 20, 10), t("small grey words", 16, 20, 80)], true);
    let lines = read_with(&language("eng"), &px, w, h);
    assert_eq!(lines.first().map(|l| l.text.as_str()), Some("Night Mode"), "{lines:#?}");
}

#[test]
fn portuguese() {
    let (w, h) = (700, 100);
    let px = picture(w, h, &[t("Ação e coração", 48, 20, 15)], false);
    let lines = read_with(&language("por"), &px, w, h);
    assert_eq!(lines.first().map(|l| l.text.as_str()), Some("Ação e coração"));
}

#[test]
fn a_username_without_a_dictionary() {
    let (w, h) = (600, 100);
    let px = picture(w, h, &[t("/xX_r00t_42", 40, 20, 20)], false);
    let lines = read_with(&username(), &px, w, h);
    assert_eq!(lines.first().map(|l| l.text.as_str()), Some("/xX_r00t_42"));
}

#[test]
fn a_file_name() {
    let (w, h) = (700, 100);
    let px = picture(w, h, &[t("IMG_2041 (copy).jpeg", 40, 20, 20)], false);
    let o = Options { dictionaries: false, blacklist: NAME_FORBIDDEN.into(), count_underscores: true, ..Default::default() };
    let lines = read_with(&o, &px, w, h);
    assert_eq!(lines.first().map(|l| l.text.as_str()), Some("IMG_2041 (copy).jpeg"));
}

#[test]
fn a_blank_picture_reads_nothing() {
    let (w, h) = (300, 80);
    let px = picture(w, h, &[], false);
    assert!(read_with(&Options { dictionaries: false, ..Default::default() }, &px, w, h).is_empty());
}

/// The width of a single '_' is learned in the session: before one is seen a run counts
/// as one; a narrower run seen later takes over; reset_underscores() forgets it.
#[test]
fn the_underscore_width_is_learned() {
    let mut eng = Engine::new();
    eng.open(&username()).unwrap();
    let (w, h) = (400, 60);
    let (two, one) = (t("ab__cd", 20, 20, 18), t("ab_cd", 20, 20, 18));
    assert_eq!(read_on(&mut eng, two, w, h), "ab_cd");
    assert_eq!(read_on(&mut eng, one, w, h), "ab_cd");
    assert_eq!(read_on(&mut eng, t("ab__cd", 20, 20, 18), w, h), "ab__cd");
    eng.reset_underscores();
    assert_eq!(read_on(&mut eng, t("ab__cd", 20, 20, 18), w, h), "ab_cd");
}

/// Runs of underscores counted by width once a single one is seen in the same font.
#[test]
fn underscore_runs() {
    let cases = [("Segoe UI", "isabela__bueno"), ("Segoe UI", "__lead"), ("Segoe UI", "tail__"), ("Segoe UI", "plain_name"), ("Segoe UI", "Lily_ZETA"), ("Tahoma", "isabela___bueno"), ("Arial", "femme_sauvage__"), ("Verdana", "isabela__bueno")];
    let mut bad = Vec::new();
    for (font, name) in cases {
        for px in [14, 16, 20, 28] {
            for weight in [400, 600] {
                let (w, h) = (30 + name.len() as i32 * px, px * 3);
                let mut eng = Engine::new();
                eng.open(&username()).unwrap();
                read_on(&mut eng, Text { s: "plain_name", px, x: 10, y: (h - px) / 2 - 2, font, weight }, w, h);
                let got = read_on(&mut eng, Text { s: name, px, x: 10, y: (h - px) / 2 - 2, font, weight }, w, h);
                if got != name {
                    bad.push(format!("{font} {px}px {weight}: {name} read as {got}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn errors_say_why() {
    let mut eng = Engine::new();
    assert!(eng.read(&Image { pixels: &[0; 16], width: 2, height: 2, stride: 8, format: Format::Bgra }).is_err(), "not open");
    let e = eng.open(&Options { model: "zzz".into(), ..Default::default() }).err().unwrap();
    assert!(e.contains("no model \"zzz\""), "{e}");
    eng.open(&Options::default()).unwrap();
    assert!(eng.read(&Image { pixels: &[0; 16], width: 4, height: 2, stride: 8, format: Format::Bgra }).is_err(), "stride");
    assert!(eng.read(&Image { pixels: &[0; 16], width: 2, height: 2, stride: 8, format: Format::Bgra }).unwrap().is_empty(), "too small");
}
