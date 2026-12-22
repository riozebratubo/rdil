//! "Did you mean" (dil_sema.cpp's first section).
//!
//! Most of what a person gets wrong in a .dil is a name: a property spelled the way another
//! toolkit spells it, a letter transposed, a capital dropped. Every error that says a name
//! is unknown offers the nearest name DIL does know, when one is near enough to be worth
//! saying. Names are compared byte by byte, as dilc's std::string does.

/// Damerau-Levenshtein, bounded: how many single-character edits -- insert, delete,
/// replace, or swap two neighbours -- turn `a` into `b`. Stops counting past `cap`.
pub fn edit_distance(a: &[u8], b: &[u8], cap: i32) -> i32 {
    let (n, m) = (a.len(), b.len());
    if n.abs_diff(m) as i32 > cap {
        return cap + 1;
    }
    let mut prev2 = vec![0i32; m + 1];
    let mut prev: Vec<i32> = (0..=m as i32).collect();
    let mut cur = vec![0i32; m + 1];
    for i in 1..=n {
        cur[0] = i as i32;
        let mut best = cur[0];
        for j in 1..=m {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            let mut v = prev[j] + 1;
            v = v.min(cur[j - 1] + 1);
            v = v.min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] && prev2[j - 2] + 1 < v {
                v = prev2[j - 2] + 1;
            }
            cur[j] = v;
            best = best.min(v);
        }
        if best > cap {
            return cap + 1;
        }
        prev2.clone_from(&prev);
        prev.clone_from(&cur);
    }
    prev[m]
}

pub fn lower_ascii(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// How far a name may be from a candidate and still be offered: one edit for a short
/// name, two for a long one, none for three letters or fewer.
fn suggestion_cap(name: &str) -> i32 {
    match name.len() {
        0..4 => 0,
        4..8 => 1,
        _ => 2,
    }
}

/// The nearest candidate to `name`, or "" when none is near enough. A candidate that
/// differs only in case always wins; otherwise the closest by edit distance, ties to the
/// one listed first.
pub fn nearest_name<S: AsRef<str>>(name: &str, candidates: &[S]) -> String {
    let cap = suggestion_cap(name);
    if cap == 0 || candidates.is_empty() {
        return String::new();
    }
    let low = lower_ascii(name);
    for c in candidates {
        let c = c.as_ref();
        if c != name && lower_ascii(c) == low {
            return c.to_string();
        }
    }
    let mut best = "";
    let mut best_d = cap + 1;
    for c in candidates {
        let c = c.as_ref();
        if c == name {
            continue;
        }
        let d = edit_distance(low.as_bytes(), lower_ascii(c).as_bytes(), cap);
        if d < best_d {
            best_d = d;
            best = c;
        }
    }
    best.to_string()
}

/// The elements an app gets only by asking dil_app() for them, and the keyword that asks.
pub fn opt_in_element(kind: &str) -> Option<&'static str> {
    match kind {
        "Audio" | "MediaPlayer" | "SoundEffect" | "AudioRecorder" => Some("AUDIO"),
        "Inbound" => Some("LINKS or SHARE_IN"),
        _ => None,
    }
}

/// What the app's Cargo.toml turns on for a dil_app() keyword.
pub fn opt_in_features(keyword: &str) -> String {
    if keyword == "LINKS or SHARE_IN" { "the `links` or `share_in` feature".into() } else { format!("the `{}` feature", keyword.to_ascii_lowercase()) }
}

/// dilc's --module for a dil_app() keyword.
pub fn opt_in_module(keyword: &str) -> String {
    if keyword == "LINKS or SHARE_IN" { "inbound".into() } else { keyword.to_ascii_lowercase() }
}

/// What an error message tacks on: "; did you mean 'color'?" or nothing at all.
pub fn did_you_mean<S: AsRef<str>>(name: &str, candidates: &[S]) -> String {
    let n = nearest_name(name, candidates);
    if n.is_empty() { n } else { format!("; did you mean '{n}'?") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions() {
        assert_eq!(did_you_mean("colr", &["color", "width"]), "; did you mean 'color'?");
        assert_eq!(did_you_mean("Color", &["color"]), "; did you mean 'color'?");
        assert_eq!(did_you_mean("wdith", &["width"]), "; did you mean 'width'?"); // a swap
        assert_eq!(did_you_mean("abc", &["abd"]), "");
        assert_eq!(edit_distance(b"kitten", b"sitting", 5), 3);
        assert_eq!(opt_in_module("LINKS or SHARE_IN"), "inbound");
    }
}
