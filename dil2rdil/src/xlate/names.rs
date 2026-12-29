//! Names: DIL's C++ ones to rdil's Rust ones.

/// rdilc's snake_case of a .dil name (a property `dlBusy` is `dl_busy`, its setter
/// `set_dl_busy`).
pub fn snake(name: &str) -> String {
    rdilc::emit::snake(name)
}

/// Plain snake_case, for a C++ name of the app's own (`fillSlides` -> `fill_slides`).
pub fn snake_plain(name: &str) -> String {
    rdilc::emit::snake_plain(name)
}

/// A C++ name that is a Rust keyword, escaped.
pub fn ident(name: &str) -> String {
    match name {
        "type" | "match" | "move" | "ref" | "fn" | "impl" | "mod" | "use" | "loop" | "where" | "crate" | "super" | "trait" | "let" | "in" | "mut" | "pub" | "dyn" | "as" | "async" | "await" | "box" | "gen" | "yield" | "macro" | "priv" | "abstract" | "final" | "override" | "unsized" | "become" | "typeof" | "self" | "Self" | "fn_" => format!("r#{name}"),
        _ => name.to_string(),
    }
}

/// The crates DIL's namespaces are (D74: one crate a module).
pub fn crate_of(ns: &str) -> Option<&'static str> {
    Some(match ns {
        "net" => "rdil_net",
        "json" => "rdil_json",
        "sql" => "rdil_sql",
        "zip" => "rdil_zip",
        "xml" => "rdil_xml",
        "search" => "rdil_search",
        "doc" => "rdil_doc",
        "wav" => "rdil_wav",
        "crypto" => "rdil_crypto",
        "secret" => "rdil_secret",
        "notify" => "rdil_notify",
        "work" => "rdil_work",
        "alarm" => "rdil_alarm",
        "push" => "rdil_push",
        "keepalive" => "rdil_keepalive",
        "autostart" => "rdil_autostart",
        "volume" => "rdil_volume",
        "sysstats" => "rdil_sysstats",
        "nowplaying" => "rdil_nowplaying",
        "files" => "rdil_files",
        "process" => "rdil_process",
        "tray" => "rdil_tray",
        "audio" => "rdil_audio",
        "ocr" => "rdil_ocr",
        "media" => "rdil_media",
        "video" => "rdil_video",
        "bt" => "rdil_bt",
        "dyn" => "rdil_dyn",
        "pdfium" => "rdil_pdfium",
        "test" => "rdil_test",
        _ => return None,
    })
}

/// Where rdil may keep what DIL calls `dil::<parts>`, most likely first.
pub fn rdil_paths(parts: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    if parts.is_empty() {
        return out;
    }
    let rest = |from: usize| parts[from..].join("::");
    // DIL names whose rdil twin lives under another module or name
    let joined = parts.join("::");
    let alias: &[&str] = match joined.as_str() {
        "after" => &["rdil_core::timer::after"],
        "every" => &["rdil_core::timer::every"],
        "cancel" => &["rdil_core::timer::cancel"],
        "dyn::store" => &["rdil_ui::dynamic::store"],
        "add_image_provider" => &["rdil_ui::pictures::add_image_provider"],
        "i18n::set_language" => &["rdil_text::i18n::set_language"],
        "i18n::set_follow_system" => &["rdil_text::i18n::set_follow_system"],
        "i18n::format_number" => &["rdil_text::i18n::format_number"],
        "i18n::language" => &["rdil_text::i18n::language"],
        "date_first_day_of_week" => &["rdil_text::date::first_day_of_week"],
        "date_now" => &["rdil_text::date::now"],
        "date_today" => &["rdil_text::date::today"],
        "Date" => &["rdil_text::date::Date"],
        "dyn::Store" => &["rdil_ui::dynamic::Store"],
        _ => &[],
    };
    out.extend(alias.iter().map(|a| a.to_string()));
    if let Some(i18n) = joined.strip_prefix("i18n::") {
        out.push(format!("rdil_text::i18n::{i18n}"));
    }
    if let Some(k) = crate_of(parts[0]) {
        if parts.len() > 1 {
            out.push(format!("{k}::{}", rest(1)));
        }
        // a module of rdil-ui's by that name (the runtime's own: settings, toast)
        out.push(format!("rdil_ui::{}", rest(0)));
        return out;
    }
    match parts[0] {
        "platform" => {
            out.push(format!("rdil_ui::screen::platform::{}", rest(1)));
            out.push(format!("rdil_ui::screen::{}", rest(1)));
            out.push(format!("rdil_ui::{}", rest(0)));
        }
        "settings" | "toast" | "keys" => out.push(format!("rdil_ui::{}", rest(0))),
        _ => {
            out.push(format!("rdil_ui::{}", rest(0)));
            out.push(format!("rdil_ui::model::{}", rest(0)));
            out.push(format!("rdil_core::{}", rest(0)));
            out.push(format!("rdil_ui::screen::{}", rest(0)));
        }
    }
    out
}

/// The index of the `)` closing the `(` at `open`.
pub fn matching_paren(s: &str, open: usize) -> usize {
    let b = s.as_bytes();
    let mut depth = 0;
    for (i, &c) in b.iter().enumerate().skip(open) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    s.len().saturating_sub(1)
}

/// A C++ string literal's text as a Rust literal (escapes kept where they mean the same).
pub fn string_lit(tok: &str) -> Option<String> {
    let t = tok.trim();
    // R"delim(...)delim": a raw string, as Rust's r#"..."#
    if let Some(r) = t.strip_prefix("R\"").or_else(|| t.strip_prefix("u8R\"")) {
        let open = r.find('(')?;
        let delim = &r[..open];
        let body = r[open + 1..].strip_suffix(&format!("){delim}\""))?;
        let mut hashes = String::from("#");
        while body.contains(&format!("\"{hashes}")) {
            hashes.push('#');
        }
        return Some(format!("r{hashes}\"{body}\"{hashes}"));
    }
    // u8"..", L".." and raw strings are not taken
    let body = t.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::from("\"");
    let mut it = body.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next()? {
                'n' => out.push_str("\\n"),
                't' => out.push_str("\\t"),
                'r' => out.push_str("\\r"),
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\'' => out.push('\''),
                '0' => out.push_str("\\0"),
                'x' => {
                    let h: String = std::iter::from_fn(|| it.next_if(|c| c.is_ascii_hexdigit())).collect();
                    let v = u32::from_str_radix(&h, 16).ok()?;
                    if v > 0x7f {
                        return None;
                    }
                    out.push_str(&format!("\\x{v:02x}"));
                }
                _ => return None,
            }
        } else {
            out.push(c);
        }
    }
    out.push('"');
    Some(out)
}

/// The bytes of a plain C++ string literal (`"..."` or `u8"..."`), its escapes decoded.
pub fn cxx_lit_bytes(tok: &str) -> Option<Vec<u8>> {
    let t = tok.trim();
    let t = t.strip_prefix("u8").unwrap_or(t);
    let body = t.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = Vec::new();
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            out.push(b[i]);
            i += 1;
            continue;
        }
        i += 1;
        let c = *b.get(i)?;
        i += 1;
        match c {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'a' => out.push(7),
            b'b' => out.push(8),
            b'f' => out.push(12),
            b'v' => out.push(11),
            b'\\' | b'"' | b'\'' | b'?' => out.push(c),
            b'x' => {
                let start = i;
                while i < b.len() && b[i].is_ascii_hexdigit() {
                    i += 1;
                }
                let v = u32::from_str_radix(std::str::from_utf8(&b[start..i]).ok()?, 16).ok()?;
                out.push(u8::try_from(v).ok()?);
            }
            b'0'..=b'7' => {
                let start = i - 1;
                while i < b.len() && i - start < 3 && (b'0'..=b'7').contains(&b[i]) {
                    i += 1;
                }
                let v = u32::from_str_radix(std::str::from_utf8(&b[start..i]).ok()?, 8).ok()?;
                out.push(u8::try_from(v).ok()?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// A Rust string literal holding `s`.
pub fn rust_str_lit(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
            // (a no-break or other invisible space is written as an escape, to be seen)
            '\u{a0}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202f}' | '\u{feff}' => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
