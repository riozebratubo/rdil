//! The system clipboard (DIL's dil_desktop.cpp clipboard_text and
//! dil_clipboard_win32.cpp): text, pictures (offered as "PNG" and CF_DIBV5, read back from
//! "PNG", then CF_DIBV5 / CF_DIB), files (CF_HDROP, as Explorer's Copy), HTML ("HTML
//! Format") and any MIME type (a format registered under its MIME name).

use rdil_sys::clipboard::{self as cb, Open};
use rdil_ui::screen::{ClipImage, ClipboardHost};

fn png_format() -> u32 {
    cb::register_format("PNG")
}

fn html_format() -> u32 {
    cb::register_format("HTML Format")
}

fn le32(p: &[u8]) -> u32 {
    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
}

/// One channel of a BI_BITFIELDS pixel: the bits `mask` picks, as 0..255.
#[derive(Clone, Copy)]
struct Channel {
    mask: u32,
    shift: u32,
    bits: u32,
}

impl Channel {
    fn new(m: u32) -> Channel {
        let (mut shift, mut bits) = (0, 0);
        if m != 0 {
            while (m >> shift) & 1 == 0 {
                shift += 1;
            }
            while shift + bits < 32 && (m >> (shift + bits)) & 1 != 0 {
                bits += 1;
            }
        }
        Channel { mask: m, shift, bits }
    }
    fn of(&self, px: u32) -> u8 {
        if self.bits == 0 {
            return 0;
        }
        let v = (px & self.mask) >> self.shift;
        if self.bits >= 8 { (v >> (self.bits - 8)) as u8 } else { (v * 255 / ((1 << self.bits) - 1)) as u8 }
    }
}

/// A DIB (BITMAPINFOHEADER or BITMAPV5HEADER, 24 or 32 bits, bottom-up or top-down,
/// BI_RGB or BI_BITFIELDS) into straight RGBA.
pub fn dib_to_rgba(p: &[u8]) -> Option<(Vec<u8>, i32, i32)> {
    const BI_RGB: u32 = 0;
    const BI_BITFIELDS: u32 = 3;
    if p.len() < 40 {
        return None;
    }
    let bi_size = le32(p) as usize;
    let width = le32(&p[4..]) as i32;
    let height = le32(&p[8..]) as i32;
    let bit_count = u16::from_le_bytes([p[14], p[15]]);
    let compression = le32(&p[16..]);
    let clr_used = le32(&p[32..]) as usize;
    // a header of a size no BITMAP*HEADER has, or longer than the block, is not one
    if bi_size < 40 || bi_size > p.len() {
        return None;
    }
    if bit_count != 32 && bit_count != 24 {
        return None;
    }
    if compression != BI_RGB && compression != BI_BITFIELDS {
        return None;
    }
    if compression == BI_BITFIELDS && bit_count != 32 {
        return None;
    }
    if width <= 0 || height == 0 || height == i32::MIN {
        return None;
    }
    let w = width;
    let top_down = height < 0;
    let h = height.abs();
    let mut off = bi_size;
    let (mut rm, mut gm, mut bm, mut am) = (0x00FF_0000u32, 0x0000_FF00u32, 0x0000_00FFu32, 0xFF00_0000u32);
    if compression == BI_BITFIELDS {
        if bi_size == 40 {
            if p.len() - off < 12 {
                return None;
            }
            (rm, gm, bm) = (le32(&p[off..]), le32(&p[off + 4..]), le32(&p[off + 8..]));
            off += 12;
        } else {
            if bi_size < 52 {
                return None;
            }
            (rm, gm, bm) = (le32(&p[40..]), le32(&p[44..]), le32(&p[48..]));
        }
        am = if bi_size >= 56 { le32(&p[52..]) } else { 0 };
    }
    if clr_used > (p.len() - off) / 4 {
        return None;
    }
    off += clr_used * 4;
    let bpp = bit_count as usize / 8;
    let stride = (w as usize * bpp + 3) & !3;
    if stride > (p.len() - off) / h as usize {
        return None;
    }
    let (r, g, b, a) = (Channel::new(rm), Channel::new(gm), Channel::new(bm), Channel::new(am));
    let pixel = |s: &[u8]| -> u32 { if bpp == 4 { le32(s) } else { s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 } };
    // 32-bit pixels with an alpha of 0 everywhere are a DIB that never set it: opaque
    let mut any_alpha = false;
    if bpp == 4 && a.bits > 0 {
        'rows: for y in 0..h as usize {
            for x in 0..w as usize {
                if a.of(pixel(&p[off + y * stride + x * 4..])) != 0 {
                    any_alpha = true;
                    break 'rows;
                }
            }
        }
    }
    let mut out = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h as usize {
        let ry = if top_down { y } else { h as usize - 1 - y };
        let row = &p[off + stride * ry..];
        for x in 0..w as usize {
            let px = pixel(&row[x * bpp..]);
            let o = &mut out[(y * w as usize + x) * 4..];
            o[0] = r.of(px);
            o[1] = g.of(px);
            o[2] = b.of(px);
            o[3] = if any_alpha { a.of(px) } else { 255 };
        }
    }
    Some((out, w, h))
}

/// UTF-16 up to the first NUL, never past the block.
fn utf16_text(bytes: &[u8]) -> String {
    let w: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
    String::from_utf16_lossy(&w)
}

fn utf16_block(text: &str) -> Vec<u8> {
    text.encode_utf16().chain(Some(0)).flat_map(|c| c.to_le_bytes()).collect()
}

/// The paths of a DROPFILES block (CF_HDROP).
fn dropfiles_paths(b: &[u8]) -> Vec<String> {
    if b.len() < 20 {
        return Vec::new();
    }
    let off = le32(b) as usize;
    let wide = le32(&b[16..]) != 0;
    let mut out = Vec::new();
    if off >= b.len() {
        return out;
    }
    let rest = &b[off..];
    if wide {
        let w: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        for p in w.split(|&c| c == 0) {
            if p.is_empty() {
                break;
            }
            out.push(String::from_utf16_lossy(p));
        }
    } else {
        for p in rest.split(|&c| c == 0) {
            if p.is_empty() {
                break;
            }
            out.push(String::from_utf8_lossy(p).into_owned());
        }
    }
    out
}

/// A Windows path as a file URL (RFC 8089), every byte but the unreserved ones, '/' and
/// the drive's ':' percent-encoded.
pub fn file_uri(path: &str) -> String {
    let mut p = path.replace('\\', "/");
    let mut out = String::from("file:");
    if p.starts_with("//") {
        out.push_str("//");
        p.drain(..2);
    } else {
        out.push_str("///");
    }
    for c in p.bytes() {
        if c == b'/' || c == b':' || c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~') {
            out.push(c as char);
        } else {
            out.push_str(&format!("%{c:02X}"));
        }
    }
    out
}

/// What a format of the clipboard is called as a MIME type ("" for a private one).
fn mime_of(f: u32) -> String {
    match f {
        cb::CF_UNICODETEXT | cb::CF_TEXT => return "text/plain".into(),
        cb::CF_DIB | cb::CF_DIBV5 => return "image/bmp".into(),
        cb::CF_HDROP => return "text/uri-list".into(),
        _ => {}
    }
    if f == html_format() {
        return "text/html".into();
    }
    if f == png_format() {
        return "image/png".into();
    }
    let n = cb::format_name(f);
    if n.contains('/') { n } else { String::new() }
}

/// The number after `key` in CF_HTML's header.
fn header_offset(doc: &str, key: &str) -> Option<usize> {
    let at = doc.find(key)? + key.len();
    let digits: String = doc[at..].chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// The clipboard as rdil-ui's ClipboardHost.
#[derive(Default)]
pub struct Clipboard;

impl ClipboardHost for Clipboard {
    fn read_text(&mut self) -> Option<String> {
        let o = Open::new(false)?;
        Some(o.get(cb::CF_UNICODETEXT).map(|b| utf16_text(&b)).unwrap_or_default())
    }

    fn write_text(&mut self, text: &str) {
        if let Some(o) = Open::new(true) {
            o.empty();
            o.set(cb::CF_UNICODETEXT, &utf16_block(text));
        }
    }

    fn has_text(&mut self) -> Option<bool> {
        Some(cb::available(cb::CF_UNICODETEXT))
    }

    fn has_image(&mut self) -> bool {
        cb::available(png_format()) || cb::available(cb::CF_DIBV5) || cb::available(cb::CF_DIB)
    }

    fn read_image(&mut self) -> Option<ClipImage> {
        let o = Open::new(false)?;
        if let Some(png) = o.get(png_format()).filter(|b| !b.is_empty()) {
            return Some(ClipImage::Encoded(png));
        }
        for f in [cb::CF_DIBV5, cb::CF_DIB] {
            if let Some(b) = o.get(f)
                && let Some((pixels, width, height)) = dib_to_rgba(&b)
            {
                return Some(ClipImage::Rgba { pixels, width, height });
            }
        }
        None
    }

    fn write_image(&mut self, _path: &str, file: &[u8], rgba: &[u8], w: i32, h: i32) -> bool {
        // CF_DIBV5, top-down 32-bit BGRA with its alpha
        let mut dib = Vec::with_capacity(124 + rgba.len());
        let mut put32 = |v: u32| dib.extend_from_slice(&v.to_le_bytes());
        put32(124); // bV5Size
        put32(w as u32);
        put32((-h) as u32);
        let mut dib2 = dib;
        dib2.extend_from_slice(&1u16.to_le_bytes()); // planes
        dib2.extend_from_slice(&32u16.to_le_bytes()); // bits
        for v in [3u32, (w * h * 4) as u32, 0, 0, 0, 0, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000, 0x7352_4742 /* LCS_sRGB */] {
            dib2.extend_from_slice(&v.to_le_bytes());
        }
        dib2.resize(124 - 16, 0); // endpoints, gammas
        dib2.extend_from_slice(&4u32.to_le_bytes()); // bV5Intent: LCS_GM_IMAGES
        dib2.resize(124, 0);
        for px in rgba.chunks_exact(4) {
            dib2.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
        let png = file.len() > 8 && file[0] == 0x89 && file[1] == b'P';
        let Some(o) = Open::new(false) else { return false };
        if !o.empty() {
            return false;
        }
        let put = o.set(cb::CF_DIBV5, &dib2);
        if png {
            o.set(png_format(), file);
        }
        put
    }

    fn read_files(&mut self) -> Vec<String> {
        if !cb::available(cb::CF_HDROP) {
            return Vec::new();
        }
        Open::new(false).and_then(|o| o.get(cb::CF_HDROP)).map(|b| dropfiles_paths(&b)).unwrap_or_default()
    }

    fn write_files(&mut self, paths: &[String]) -> bool {
        // DROPFILES, then the wide paths each ended by a nul, then one more
        let mut all: Vec<u16> = Vec::new();
        for p in paths.iter().filter(|p| !p.is_empty()) {
            let full = std::path::absolute(p).map(|a| a.to_string_lossy().into_owned()).unwrap_or_else(|_| p.clone());
            all.extend(full.encode_utf16());
            all.push(0);
        }
        if all.is_empty() {
            return false;
        }
        all.push(0);
        let mut buf = Vec::new();
        for v in [20u32, 0, 0, 0, 1] {
            buf.extend_from_slice(&v.to_le_bytes()); // pFiles, pt.x, pt.y, fNC, fWide
        }
        for c in all {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        let Some(o) = Open::new(false) else { return false };
        if !o.empty() || !o.set(cb::CF_HDROP, &buf) {
            return false;
        }
        // "Copy", not "cut": Explorer pastes a copy and leaves the files where they are
        o.set(cb::register_format("Preferred DropEffect"), &1u32.to_le_bytes());
        true
    }

    fn read_html(&mut self) -> String {
        let Some(o) = Open::new(false) else { return String::new() };
        let mut doc = o.get(html_format()).unwrap_or_default();
        while doc.last() == Some(&0) {
            doc.pop();
        }
        let doc = String::from_utf8_lossy(&doc).into_owned();
        if doc.is_empty() {
            return String::new();
        }
        let range = |a: &str, b: &str| match (header_offset(&doc, a), header_offset(&doc, b)) {
            (Some(f), Some(t)) if f <= t && t <= doc.len() => Some((f, t)),
            _ => None,
        };
        match range("StartFragment:", "EndFragment:").or_else(|| range("StartHTML:", "EndHTML:")) {
            Some((f, t)) => doc.get(f..t).unwrap_or_default().to_string(),
            None => String::new(),
        }
    }

    fn write_html(&mut self, html: &str, plain: &str) -> bool {
        // the header's numbers ten digits wide, so its length is known before they are
        let head = |a: usize, b: usize, c: usize, d: usize| format!("Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n");
        let pre = "<html><body>\r\n<!--StartFragment-->";
        let post = "<!--EndFragment-->\r\n</body></html>";
        let hl = head(0, 0, 0, 0).len();
        let (start_html, start_frag) = (hl, hl + pre.len());
        let (end_frag, end_html) = (start_frag + html.len(), start_frag + html.len() + post.len());
        let mut doc = format!("{}{pre}{html}{post}", head(start_html, end_html, start_frag, end_frag)).into_bytes();
        doc.push(0);
        let Some(o) = Open::new(false) else { return false };
        if !o.empty() {
            return false;
        }
        let ok = o.set(html_format(), &doc);
        o.set(cb::CF_UNICODETEXT, &utf16_block(if plain.is_empty() { html } else { plain }));
        ok
    }

    fn formats(&mut self) -> Vec<String> {
        let Some(o) = Open::new(false) else { return Vec::new() };
        let mut out: Vec<String> = Vec::new();
        for f in o.formats() {
            let m = mime_of(f);
            if !m.is_empty() && !out.contains(&m) {
                out.push(m);
            }
        }
        out
    }

    fn read_data(&mut self, mime: &str) -> Vec<u8> {
        match mime {
            "text/html" => return self.read_html().into_bytes(),
            "text/uri-list" => return self.read_files().iter().map(|p| file_uri(p) + "\r\n").collect::<String>().into_bytes(),
            _ => {}
        }
        let Some(o) = Open::new(false) else { return Vec::new() };
        if mime == "text/plain" {
            return o.get(cb::CF_UNICODETEXT).map(|b| utf16_text(&b).into_bytes()).unwrap_or_default();
        }
        let f = if mime == "image/png" { png_format() } else { cb::register_format(mime) };
        if f == 0 || !cb::available(f) {
            return Vec::new();
        }
        o.get(f).unwrap_or_default()
    }

    fn write_data(&mut self, mime: &str, bytes: &[u8]) -> bool {
        if mime == "text/html" {
            return self.write_html(&String::from_utf8_lossy(bytes), "");
        }
        let Some(o) = Open::new(false) else { return false };
        if !o.empty() {
            return false;
        }
        if mime == "text/plain" {
            return o.set(cb::CF_UNICODETEXT, &utf16_block(&String::from_utf8_lossy(bytes)));
        }
        let f = if mime == "image/png" { png_format() } else { cb::register_format(mime) };
        f != 0 && o.set(f, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris() {
        assert_eq!(file_uri("C:\\a b\\c#d.txt"), "file:///C:/a%20b/c%23d.txt");
        assert_eq!(file_uri("\\\\server\\share\\x"), "file://server/share/x");
    }

    #[test]
    fn dib_bottom_up_24() {
        // a 1x2 24-bit bottom-up DIB: the bottom row first
        let mut d = vec![0u8; 40];
        d[0] = 40;
        d[4] = 1;
        d[8] = 2;
        d[12] = 1;
        d[14] = 24;
        d.extend_from_slice(&[255, 0, 0, 0]); // bottom: blue (BGR), padded to 4
        d.extend_from_slice(&[0, 0, 255, 0]); // top: red
        let (px, w, h) = dib_to_rgba(&d).unwrap();
        assert_eq!((w, h), (1, 2));
        assert_eq!(&px[..4], &[255, 0, 0, 255]);
        assert_eq!(&px[4..], &[0, 0, 255, 255]);
    }
}
