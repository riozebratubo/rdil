//! rdil-ocr: reading text out of pixels with Tesseract (DIL's dil/ocr; the app's OCR, the
//! facade's `ocr` feature).
//!
//! ```ignore
//! let mut eng = rdil_ocr::Engine::new();
//! eng.open(&rdil_ocr::Options { model: "eng".into(), ..Default::default() })?;
//! for l in eng.read(&rdil_ocr::Image { pixels: &px, width: w, height: h, stride: w * 4, format: Format::Bgra })? {
//!     use_it(&l.text, l.height);
//! }
//! ```
//!
//! Tesseract 5 (LSTM only) and Leptonica, built by this crate's build script (Windows);
//! the models (*.traineddata) are files in a folder, by default `tessdata` beside the
//! program. An Engine is one Tesseract instance: slow to open, fast to reuse, used by one
//! thread at a time. Elsewhere available() is false and open() fails.

// the engine's own half is Windows' for now: unused elsewhere
#![cfg_attr(not(rdil_tesseract), allow(dead_code))]

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Box {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Word {
    pub text: String,
    pub bbox: Box,
    /// 0..100
    pub confidence: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// the words joined by single spaces
    pub text: String,
    pub bbox: Box,
    /// Tesseract's row height (x-height plus ascenders), in the image's pixels: the
    /// measure to compare font sizes by
    pub height: f32,
    /// 0..100, the words' mean
    pub confidence: f32,
    pub words: Vec<Word>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// B G R A in memory: a Windows DIB
    Bgra,
    Rgba,
    Gray,
}

pub struct Image<'a> {
    pub pixels: &'a [u8],
    pub width: i32,
    pub height: i32,
    /// bytes per row
    pub stride: i32,
    pub format: Format,
}

/// How Tesseract splits the picture into lines (its page segmentation mode).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Auto = 3,
    SingleBlock = 6,
    SingleLine = 7,
    Sparse = 11,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// a traineddata stem, or several joined by '+' ("eng+por")
    pub model: String,
    /// the language's word lists: off for names, codes, file names
    pub dictionaries: bool,
    pub whitelist: String,
    pub blacklist: String,
    pub layout: Layout,
    /// 1..4, 0 = chosen by the picture's size
    pub upscale: i32,
    /// light text on a dark background turned around when the picture is mostly dark
    pub auto_invert: bool,
    /// runs of '_' counted by their width against the narrowest run seen (a single '_')
    pub count_underscores: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options { model: "eng".into(), dictionaries: true, whitelist: String::new(), blacklist: String::new(), layout: Layout::Auto, upscale: 0, auto_invert: true, count_underscores: false }
    }
}

static DATA_DIR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

const SEP: char = if cfg!(windows) { '\\' } else { '/' };

/// Whether this build has an OCR engine at all: Tesseract was built for its target (build.rs:
/// Windows, Linux, the Mac and Android; D92 stage 4).
pub fn available() -> bool {
    cfg!(rdil_tesseract)
}

fn exe_dir() -> String {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned())).unwrap_or_default()
}

/// Where models are looked for: set_data_dir()'s, else `tessdata` beside the program,
/// else the folder the build's models were fetched into.
pub fn data_dir() -> String {
    let set = DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !set.is_empty() {
        return set;
    }
    #[cfg(target_os = "android")]
    return android_models();
    #[cfg(not(target_os = "android"))]
    {
        // the Mac's app keeps them in its Resources (D92 stage 4)
        let beside = if cfg!(target_os = "macos") && !std::path::Path::new(&format!("{}{SEP}tessdata", exe_dir())).is_dir() { format!("{}/../Resources/tessdata", exe_dir()) } else { format!("{}{SEP}tessdata", exe_dir()) };
        if std::path::Path::new(&beside).is_dir() {
            return beside;
        }
        if let Some(f) = option_env!("RDIL_OCR_TESSDATA")
            && std::path::Path::new(f).is_dir()
        {
            return f.to_string();
        }
        beside
    }
}

/// Android: the models ride in the APK's assets (tessdata/<lang>.traineddata, rdilc packs them
/// for an app with the `ocr` feature); Tesseract reads files, so they are copied out once into
/// the app's files folder (DIL's dil_ocr_tesseract.cpp, D92 stage 4).
#[cfg(target_os = "android")]
fn android_models() -> String {
    let to = format!("{}/tessdata", rdil_host_android::activity::files_dir());
    let _ = std::fs::create_dir_all(&to);
    for lang in ["eng", "por", "osd"] {
        let file = format!("{to}/{lang}.traineddata");
        if std::path::Path::new(&file).is_file() {
            continue;
        }
        if let Some(bytes) = rdil_ui::pictures::read_asset(&format!("tessdata/{lang}.traineddata")) {
            let tmp = format!("{file}.tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
        }
    }
    to
}

pub fn set_data_dir(dir: &str) {
    *DATA_DIR.lock().unwrap_or_else(|e| e.into_inner()) = dir.to_string();
}

/// The models in data_dir() ("eng", "por", ...), sorted, osd left out.
pub fn models() -> Vec<String> {
    let mut m: Vec<String> = std::fs::read_dir(data_dir()).map(|rd| rd.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".traineddata").map(str::to_string)).filter(|n| n != "osd").collect()).unwrap_or_default();
    m.sort();
    m
}

fn models_present(dir: &str, model: &str) -> Result<(), String> {
    for one in model.split('+') {
        if one.is_empty() || !std::path::Path::new(&format!("{dir}{SEP}{one}.traineddata")).is_file() {
            return Err(one.to_string());
        }
    }
    Ok(())
}

/// Gray (inverted when mostly dark), scaled up `scale` times bilinearly: what Tesseract
/// reads.
pub fn prepare(im: &Image, scale: i32, auto_invert: bool) -> (Vec<u8>, i32, i32) {
    let (w, h) = (im.width as usize, im.height as usize);
    let mut gray = vec![0u8; w * h];
    let mut sum = 0u64;
    for y in 0..h {
        let row = &im.pixels[y * im.stride as usize..];
        for x in 0..w {
            let v = match im.format {
                Format::Gray => i32::from(row[x]),
                f => {
                    let p = &row[x * 4..x * 4 + 4];
                    let (r, g, b) = if f == Format::Bgra { (p[2], p[1], p[0]) } else { (p[0], p[1], p[2]) };
                    (i32::from(r) * 77 + i32::from(g) * 150 + i32::from(b) * 29) >> 8
                }
            };
            gray[y * w + x] = v as u8;
            sum += v as u64;
        }
    }
    if auto_invert && w > 0 && h > 0 && sum / ((w * h) as u64) < 110 {
        for v in &mut gray {
            *v = 255 - *v;
        }
    }
    if scale <= 1 {
        return (gray, w as i32, h as i32);
    }
    let s = scale as usize;
    let (ow, oh) = (w * s, h * s);
    let mut big = vec![0u8; ow * oh];
    for y in 0..oh {
        let sy = ((2 * y as i32 + 1) * 128) / scale - 128;
        let y0 = (sy >> 8).clamp(0, h as i32 - 1) as usize;
        let y1 = (y0 + 1).min(h - 1);
        let fy = if sy < 0 { 0 } else { sy & 255 };
        for x in 0..ow {
            let sx = ((2 * x as i32 + 1) * 128) / scale - 128;
            let x0 = (sx >> 8).clamp(0, w as i32 - 1) as usize;
            let x1 = (x0 + 1).min(w - 1);
            let fx = if sx < 0 { 0 } else { sx & 255 };
            let top = i32::from(gray[y0 * w + x0]) * (256 - fx) + i32::from(gray[y0 * w + x1]) * fx;
            let bot = i32::from(gray[y1 * w + x0]) * (256 - fx) + i32::from(gray[y1 * w + x1]) * fx;
            big[y * ow + x] = ((top * (256 - fy) + bot * fy + (1 << 15)) >> 16) as u8;
        }
    }
    (big, ow as i32, oh as i32)
}

fn auto_scale(w: i32, h: i32) -> i32 {
    match w.max(h) {
        m if m <= 400 => 3,
        m if m <= 1600 => 2,
        _ => 1,
    }
}

#[derive(Clone, Debug, Default)]
struct Tok {
    l: i32,
    t: i32,
    r: i32,
    b: i32,
    text: String,
    conf: f32,
    /// Tesseract's word
    word: i32,
}

#[derive(Clone, Debug, Default)]
struct RawLine {
    l: i32,
    t: i32,
    r: i32,
    b: i32,
    row_h: f32,
    /// the baseline's y, -1 when Tesseract gave none
    base: i32,
    toks: Vec<Tok>,
}

/// Otsu's threshold of a gray picture.
fn otsu(g: &[u8]) -> i32 {
    let mut hist = [0u64; 256];
    for &v in g {
        hist[v as usize] += 1;
    }
    let total = g.len() as f64;
    let sum: f64 = (0..256).map(|i| i as f64 * hist[i] as f64).sum();
    let (mut sum_b, mut w_b, mut best, mut thr) = (0.0, 0.0, -1.0, 128);
    for (i, &n) in hist.iter().enumerate() {
        w_b += n as f64;
        if w_b == 0.0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f == 0.0 {
            break;
        }
        sum_b += i as f64 * n as f64;
        let (m_b, m_f) = (sum_b / w_b, (sum - sum_b) / w_f);
        let between = w_b * w_f * (m_b - m_f) * (m_b - m_f);
        if between > best {
            best = between;
            thr = i as i32 + 1;
        }
    }
    thr
}

struct Run {
    line: usize,
    first: usize,
    last: usize,
    /// the stroke's ink, x1 exclusive
    x0: i32,
    x1: i32,
    /// its width over the line's row height
    share: f32,
}

fn measure(run: &mut Run, line: &RawLine, gray: &[u8], pw: i32, ph: i32, thr: i32, row_h: f32) {
    let mut l = line.toks[run.first].l;
    let (mut r, mut t, mut b) = (line.toks[run.first].r, line.toks[run.first].t, line.toks[run.first].b);
    for k in &line.toks[run.first + 1..=run.last] {
        l = l.min(k.l);
        r = r.max(k.r);
        t = t.min(k.t);
        b = b.max(k.b);
    }
    run.x0 = l;
    run.x1 = (l + 1).max(r);
    let y0 = (if line.base >= 0 { line.base - (0.15 * row_h) as i32 } else { t - 2 }).max(0);
    let y1 = (ph - 1).min((b + 2).max(line.b + 2).max(line.base + (0.4 * row_h) as i32));
    let (xl, xr) = (l.max(0), r.min(pw));
    let mut best = 0;
    for y in y0..=y1 {
        let row = &gray[(y * pw) as usize..((y + 1) * pw) as usize];
        let mut x = 0;
        while x < pw {
            if i32::from(row[x as usize]) >= thr {
                x += 1;
                continue;
            }
            let mut e = x;
            while e < pw && i32::from(row[e as usize]) < thr {
                e += 1;
            }
            if x < xr && e > xl && e - x > best {
                best = e - x;
                run.x0 = x;
                run.x1 = e;
            }
            x = e;
        }
    }
}

/// Underscores Tesseract did not read at all: flat strokes below the baseline.
fn find_missed(lines: &mut [RawLine], gray: &[u8], pw: i32, ph: i32, thr: i32) {
    const MIN_WIDTH: f32 = 0.25;
    const MAX_THICK: f32 = 0.15;
    for line in lines.iter_mut() {
        if line.base < 0 || line.toks.is_empty() {
            continue;
        }
        let row_h = if line.row_h > 0.0 { line.row_h } else { (line.b - line.t).max(1) as f32 };
        let y0 = line.base + ((0.03 * row_h) as i32).max(1);
        let y1 = (ph - 1).min(line.base + (0.4 * row_h) as i32);
        let minw = ((MIN_WIDTH * row_h) as i32).max(3);
        let (mut lx, mut rx) = (pw, 0);
        for k in &line.toks {
            lx = lx.min(k.l);
            rx = rx.max(k.r);
        }
        lx = (lx.min(line.l) - row_h as i32).max(0);
        rx = (rx.max(line.r) + row_h as i32).min(pw);
        // (x0, x1, top, bottom)
        let mut bars: Vec<(i32, i32, i32, i32)> = Vec::new();
        for y in y0..=y1 {
            let row = &gray[(y * pw) as usize..((y + 1) * pw) as usize];
            let mut x = lx;
            while x < rx {
                if i32::from(row[x as usize]) >= thr {
                    x += 1;
                    continue;
                }
                let mut e = x;
                while e < rx && i32::from(row[e as usize]) < thr {
                    e += 1;
                }
                if e - x >= minw {
                    let mut joined = false;
                    for b in &mut bars {
                        if b.3 == y - 1 && e.min(b.1) - x.max(b.0) > (e - x) / 2 {
                            b.0 = b.0.min(x);
                            b.1 = b.1.max(e);
                            b.3 = y;
                            joined = true;
                            break;
                        }
                    }
                    if !joined {
                        bars.push((x, e, y, y));
                    }
                }
                x = e;
            }
        }
        for &(bx0, bx1, top, bottom) in &bars {
            let w = bx1 - bx0;
            if bottom - top + 1 > ((MAX_THICK * row_h) as i32).max(2) {
                // a block, not a stroke
                continue;
            }
            let mut crossed = 0;
            for x in bx0..bx1 {
                if (line.base + 1..top).any(|y| i32::from(gray[(y * pw + x) as usize]) < thr) {
                    crossed += 1;
                }
            }
            if crossed * 10 > w * 3 {
                continue;
            }
            if line.toks.iter().any(|k| k.text == "_" && bx1.min(k.r) - bx0.max(k.l) > w * 3 / 10) {
                continue;
            }
            let mid = (bx0 + bx1) / 2;
            let at = line.toks.iter().take_while(|k| (k.l + k.r) / 2 <= mid).count();
            let prev = at.checked_sub(1).map(|i| line.toks[i].clone());
            let next = line.toks.get(at).cloned();
            let mut tok = Tok { text: "_".into(), conf: 50.0, l: bx0, r: bx1, t: line.base, b: bottom + 1, word: prev.as_ref().map_or_else(|| next.as_ref().map_or(0, |n| n.word), |p| p.word) };
            if let (Some(p), Some(n)) = (&prev, &next)
                && p.word != n.word
            {
                let (gap_l, gap_r) = (p.r, n.l);
                if bx0 <= gap_l + (0.3 * row_h) as i32 && bx1 >= gap_r - (0.3 * row_h) as i32 {
                    let (from, to) = (n.word, p.word);
                    for k in &mut line.toks {
                        if k.word == from {
                            k.word = to;
                        }
                    }
                    tok.word = to;
                }
            }
            if let Some(p) = &prev
                && p.r > bx0
                && p.l < bx0
            {
                line.toks[at - 1].r = bx0;
            }
            line.toks.insert(at, tok);
        }
    }
}

fn count_runs(lines: &mut [RawLine], gray: &[u8], pw: i32, ph: i32, unit: &mut f32) {
    const MIN_SHARE: f32 = 0.2;
    let thr = otsu(gray);
    find_missed(lines, gray, pw, ph, thr);
    let mut runs = Vec::new();
    for (li, line) in lines.iter().enumerate() {
        let row_h = if line.row_h > 0.0 { line.row_h } else { (line.b - line.t).max(1) as f32 };
        let mut i = 0;
        while i < line.toks.len() {
            if line.toks[i].text != "_" {
                i += 1;
                continue;
            }
            let mut j = i;
            while j + 1 < line.toks.len() && line.toks[j + 1].text == "_" {
                j += 1;
            }
            let mut run = Run { line: li, first: i, last: j, x0: 0, x1: 0, share: 0.0 };
            measure(&mut run, line, gray, pw, ph, thr, row_h);
            run.share = (run.x1 - run.x0) as f32 / row_h;
            if run.share >= MIN_SHARE && (*unit <= 0.0 || run.share < *unit) {
                *unit = run.share;
            }
            runs.push(run);
            i = j + 1;
        }
    }
    for run in runs.iter().rev() {
        let line = &mut lines[run.line];
        let n = if *unit > 0.0 { ((run.share / *unit).round() as usize).max(1) } else { 1 };
        let mut tok = line.toks[run.first].clone();
        let mut conf = 0.0;
        for k in &line.toks[run.first..=run.last] {
            tok.t = tok.t.min(k.t);
            tok.b = tok.b.max(k.b);
            conf += k.conf;
        }
        tok.l = line.toks[run.first].l.min(run.x0);
        tok.r = line.toks[run.last].r.max(run.x1);
        tok.conf = conf / (run.last - run.first + 1) as f32;
        tok.text = "_".repeat(n);
        line.toks.splice(run.first..=run.last, [tok]);
    }
}

fn unscale(l: i32, t: i32, r: i32, b: i32, inv: f32) -> Box {
    Box { x: (l as f32 * inv) as i32, y: (t as f32 * inv) as i32, w: ((r - l) as f32 * inv + 0.5) as i32, h: ((b - t) as f32 * inv + 0.5) as i32 }
}

fn to_line(raw: &RawLine, inv: f32) -> Line {
    let mut line = Line { bbox: unscale(raw.l, raw.t, raw.r, raw.b, inv), height: raw.row_h * inv, ..Default::default() };
    let mut cur = Word::default();
    let (mut l, mut t, mut r, mut b, mut conf, mut counted) = (0, 0, 0, 0, 0.0f32, 0);
    let flush = |w: &mut Word, line: &mut Line, l, t, r, b, conf: f32, counted: i32| {
        if w.text.is_empty() {
            return;
        }
        w.bbox = unscale(l, t, r, b, inv);
        w.confidence = if counted > 0 { conf / counted as f32 } else { 100.0 };
        line.words.push(std::mem::take(w));
    };
    for (i, k) in raw.toks.iter().enumerate() {
        if i == 0 || k.word != raw.toks[i - 1].word {
            flush(&mut cur, &mut line, l, t, r, b, conf, counted);
            (l, t, r, b) = (k.l, k.t, k.r, k.b);
            conf = 0.0;
            counted = 0;
        }
        cur.text.push_str(&k.text);
        l = l.min(k.l);
        t = t.min(k.t);
        r = r.max(k.r);
        b = b.max(k.b);
        conf += k.conf;
        counted += 1;
    }
    flush(&mut cur, &mut line, l, t, r, b, conf, counted);
    line.text = line.words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    line.confidence = if line.words.is_empty() { 0.0 } else { line.words.iter().map(|w| w.confidence).sum::<f32>() / line.words.len() as f32 };
    if !line.words.is_empty() {
        let (bl, br) = raw.toks.iter().fold((raw.l, raw.r), |(a, z), k| (a.min(k.l), z.max(k.r)));
        line.bbox = unscale(bl, raw.t, br, raw.b, inv);
    }
    line
}

#[cfg(rdil_tesseract)]
mod tess {
    use core::ffi::{c_char, c_int, c_void};

    pub type Api = *mut c_void;
    pub type ResultIt = *mut c_void;
    pub type PageIt = *mut c_void;

    pub const RIL_TEXTLINE: c_int = 2;
    pub const RIL_WORD: c_int = 3;
    pub const RIL_SYMBOL: c_int = 4;
    pub const OEM_LSTM_ONLY: c_int = 1;

    unsafe extern "C" {
        pub fn TessBaseAPICreate() -> Api;
        pub fn TessBaseAPIDelete(h: Api);
        pub fn TessBaseAPIInit4(h: Api, datapath: *const c_char, language: *const c_char, mode: c_int, configs: *mut *mut c_char, configs_size: c_int, vars: *mut *mut c_char, values: *mut *mut c_char, vars_size: usize, set_only_non_debug: c_int) -> c_int;
        pub fn TessBaseAPISetVariable(h: Api, name: *const c_char, value: *const c_char) -> c_int;
        pub fn TessBaseAPISetPageSegMode(h: Api, mode: c_int);
        pub fn TessBaseAPISetImage(h: Api, data: *const u8, w: c_int, hh: c_int, bpp: c_int, bpl: c_int);
        pub fn TessBaseAPISetSourceResolution(h: Api, ppi: c_int);
        pub fn TessBaseAPIRecognize(h: Api, monitor: *mut c_void) -> c_int;
        pub fn TessBaseAPIGetIterator(h: Api) -> ResultIt;
        pub fn TessBaseAPIClear(h: Api);
        pub fn TessBaseAPIEnd(h: Api);
        pub fn TessResultIteratorGetPageIterator(it: ResultIt) -> PageIt;
        pub fn TessResultIteratorGetUTF8Text(it: ResultIt, level: c_int) -> *mut c_char;
        pub fn TessResultIteratorConfidence(it: ResultIt, level: c_int) -> f32;
        pub fn TessResultIteratorNext(it: ResultIt, level: c_int) -> c_int;
        pub fn TessResultIteratorDelete(it: ResultIt);
        pub fn TessPageIteratorIsAtBeginningOf(it: PageIt, level: c_int) -> c_int;
        pub fn TessPageIteratorBoundingBox(it: PageIt, level: c_int, l: *mut c_int, t: *mut c_int, r: *mut c_int, b: *mut c_int) -> c_int;
        pub fn TessPageIteratorBaseline(it: PageIt, level: c_int, x1: *mut c_int, y1: *mut c_int, x2: *mut c_int, y2: *mut c_int) -> c_int;
        pub fn TessDeleteText(text: *const c_char);
        pub fn setMsgSeverity(sev: c_int) -> c_int;
        /// c/row.cpp
        pub fn rdil_tess_row_height(it: ResultIt, row_h: *mut f32) -> c_int;
    }
}

/// One Tesseract instance.
pub struct Engine {
    #[cfg(rdil_tesseract)]
    api: tess::Api,
    options: Options,
    open: bool,
    underscore_unit: f32,
}

// SAFETY: an Engine is used by one thread at a time (&mut self); Tesseract's instance has
// no thread affinity.
#[cfg(rdil_tesseract)]
unsafe impl Send for Engine {}

impl Default for Engine {
    fn default() -> Engine {
        Engine::new()
    }
}

impl Engine {
    pub fn new() -> Engine {
        Engine {
            #[cfg(rdil_tesseract)]
            // SAFETY: a plain constructor; deleted on drop.
            api: unsafe { tess::TessBaseAPICreate() },
            options: Options::default(),
            open: false,
            underscore_unit: 0.0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn options(&self) -> &Options {
        &self.options
    }

    pub fn close(&mut self) {
        #[cfg(rdil_tesseract)]
        if self.open {
            // SAFETY: a live instance.
            unsafe { tess::TessBaseAPIEnd(self.api) };
        }
        self.open = false;
    }

    /// Loads the model; Err says why (not there, or Tesseract would not start). Opening
    /// again replaces it.
    pub fn open(&mut self, options: &Options) -> Result<(), String> {
        self.close();
        let dir = data_dir();
        if let Err(missing) = models_present(&dir, &options.model) {
            return Err(format!("no model \"{missing}\" in {dir}"));
        }
        #[cfg(not(rdil_tesseract))]
        {
            let _ = options;
            Err("there is no OCR engine on this platform yet".into())
        }
        #[cfg(rdil_tesseract)]
        {
            use std::ffi::CString;
            let c = |s: &str| CString::new(s).unwrap_or_default();
            let names: Vec<CString> = if options.dictionaries { Vec::new() } else { ["load_system_dawg", "load_freq_dawg", "load_punc_dawg", "load_number_dawg", "load_unambig_dawg", "load_bigram_dawg"].iter().map(|v| c(v)).collect() };
            let values: Vec<CString> = names.iter().map(|_| c("0")).collect();
            let mut np: Vec<*mut core::ffi::c_char> = names.iter().map(|s| s.as_ptr() as *mut _).collect();
            let mut vp: Vec<*mut core::ffi::c_char> = values.iter().map(|s| s.as_ptr() as *mut _).collect();
            let (cd, cm) = (c(&dir), c(&options.model));
            // SAFETY: NUL-terminated strings alive across the calls; the variable lists
            // of equal length.
            unsafe {
                tess::setMsgSeverity(6);
                if tess::TessBaseAPIInit4(self.api, cd.as_ptr(), cm.as_ptr(), tess::OEM_LSTM_ONLY, core::ptr::null_mut(), 0, np.as_mut_ptr(), vp.as_mut_ptr(), np.len(), 0) != 0 {
                    tess::TessBaseAPIEnd(self.api);
                    return Err(format!("Tesseract would not start with \"{}\" from {dir}", options.model));
                }
                tess::TessBaseAPISetVariable(self.api, c"tessedit_char_whitelist".as_ptr(), c(&options.whitelist).as_ptr());
                tess::TessBaseAPISetVariable(self.api, c"tessedit_char_blacklist".as_ptr(), c(&options.blacklist).as_ptr());
                tess::TessBaseAPISetVariable(self.api, c"debug_file".as_ptr(), c"NUL".as_ptr());
                tess::TessBaseAPISetPageSegMode(self.api, options.layout as i32);
            }
            self.options = options.clone();
            self.open = true;
            self.underscore_unit = 0.0;
            Ok(())
        }
    }

    #[cfg(rdil_tesseract)]
    fn symbols(&self) -> Vec<RawLine> {
        let mut out: Vec<RawLine> = Vec::new();
        // SAFETY: the iterator of the last recognition, deleted below; each text freed
        // with TessDeleteText.
        unsafe {
            let it = tess::TessBaseAPIGetIterator(self.api);
            if it.is_null() {
                return out;
            }
            let pi = tess::TessResultIteratorGetPageIterator(it);
            let mut word = -1;
            loop {
                if tess::TessPageIteratorIsAtBeginningOf(pi, tess::RIL_TEXTLINE) != 0 {
                    let mut line = RawLine { base: -1, ..Default::default() };
                    tess::TessPageIteratorBoundingBox(pi, tess::RIL_TEXTLINE, &mut line.l, &mut line.t, &mut line.r, &mut line.b);
                    tess::rdil_tess_row_height(it, &mut line.row_h);
                    let (mut x1, mut y1, mut x2, mut y2) = (0, 0, 0, 0);
                    if tess::TessPageIteratorBaseline(pi, tess::RIL_TEXTLINE, &mut x1, &mut y1, &mut x2, &mut y2) != 0 {
                        line.base = (y1 + y2) / 2;
                    }
                    out.push(line);
                }
                if tess::TessPageIteratorIsAtBeginningOf(pi, tess::RIL_WORD) != 0 {
                    word += 1;
                }
                let txt = tess::TessResultIteratorGetUTF8Text(it, tess::RIL_SYMBOL);
                if !txt.is_null() {
                    let s = core::ffi::CStr::from_ptr(txt).to_string_lossy().into_owned();
                    tess::TessDeleteText(txt);
                    if !s.is_empty()
                        && let Some(line) = out.last_mut()
                    {
                        let mut tok = Tok { text: s, conf: tess::TessResultIteratorConfidence(it, tess::RIL_SYMBOL), word, ..Default::default() };
                        tess::TessPageIteratorBoundingBox(pi, tess::RIL_SYMBOL, &mut tok.l, &mut tok.t, &mut tok.r, &mut tok.b);
                        line.toks.push(tok);
                    }
                }
                if tess::TessResultIteratorNext(it, tess::RIL_SYMBOL) == 0 {
                    break;
                }
            }
            tess::TessResultIteratorDelete(it);
        }
        out
    }

    /// The lines found, top to bottom; Err on an error.
    pub fn read(&mut self, image: &Image) -> Result<Vec<Line>, String> {
        if !self.open {
            return Err("the OCR engine is not open".into());
        }
        if image.pixels.is_empty() || image.width <= 0 || image.height <= 0 {
            return Err("an empty picture".into());
        }
        let need = i64::from(image.width) * if image.format == Format::Gray { 1 } else { 4 };
        if i64::from(image.stride) < need || image.pixels.len() < image.stride as usize * (image.height as usize - 1) + need as usize {
            return Err("the picture's stride is smaller than its rows".into());
        }
        if image.width < 3 || image.height < 3 {
            // Tesseract refuses pictures this small; there is no text in them
            return Ok(Vec::new());
        }
        let o = self.options.clone();
        let scale = if o.upscale > 0 { o.upscale.min(4) } else { auto_scale(image.width, image.height) };
        let (gray, pw, ph) = prepare(image, scale, o.auto_invert);
        #[cfg(not(rdil_tesseract))]
        {
            let _ = (gray, pw, ph);
            Err("there is no OCR engine on this platform yet".into())
        }
        #[cfg(rdil_tesseract)]
        {
            // SAFETY: the gray picture outlives the recognition (cleared below).
            let ok = unsafe {
                tess::TessBaseAPISetImage(self.api, gray.as_ptr(), pw, ph, 1, pw);
                tess::TessBaseAPISetSourceResolution(self.api, 96 * scale);
                tess::TessBaseAPIRecognize(self.api, core::ptr::null_mut()) == 0
            };
            if !ok {
                // SAFETY: as above.
                unsafe { tess::TessBaseAPIClear(self.api) };
                return Err("Tesseract could not read the picture".into());
            }
            let mut raw = self.symbols();
            // SAFETY: as above.
            unsafe { tess::TessBaseAPIClear(self.api) };
            if std::env::var_os("DIL_OCR_DEBUG").is_some() {
                for l in &raw {
                    eprintln!("line l {} t {} r {} b {} base {} row_h {:.1}", l.l, l.t, l.r, l.b, l.base, l.row_h);
                }
            }
            if o.count_underscores {
                count_runs(&mut raw, &gray, pw, ph, &mut self.underscore_unit);
            }
            let inv = 1.0 / scale as f32;
            let mut lines = Vec::new();
            for r in &raw {
                let mut l = to_line(r, inv);
                if l.words.is_empty() {
                    continue;
                }
                if l.height <= 0.0 {
                    l.height = l.bbox.h as f32;
                }
                lines.push(l);
            }
            Ok(lines)
        }
    }

    /// Forgets the single underscore's width learned so far.
    pub fn reset_underscores(&mut self) {
        self.underscore_unit = 0.0;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.close();
        #[cfg(rdil_tesseract)]
        // SAFETY: deleted once.
        unsafe {
            tess::TessBaseAPIDelete(self.api)
        };
    }
}
