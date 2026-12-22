//! The public suffix list (DIL's dil_net_psl.cpp): which names are shared by strangers
//! ("co.uk", "github.io") and so may not be given a cookie meant for one site.
//!
//! Mozilla's list, compiled in by tools/net/gen-psl.py (psl/psl.bin: every rule in ASCII,
//! sorted, raw-DEFLATEd), inflated the first time anything asks and binary-searched. The
//! list's own algorithm: the longest rule a name matches, "*.x" any one label before x,
//! "!y.x" an exception; no rule at all is the last label.

use std::sync::OnceLock;

include!("../psl/psl_meta.rs");
static PSL: &[u8] = include_bytes!("../psl/psl.bin");

struct Table {
    text: Vec<u8>,
    /// (start, length) of each rule, in sorted order
    lines: Vec<(u32, u32)>,
}

fn table() -> Option<&'static Table> {
    static T: OnceLock<Option<Table>> = OnceLock::new();
    T.get_or_init(|| {
        let mut text = Vec::new();
        rdil_image::inflate::inflate(PSL, &mut text, PSL_TEXT_SIZE, PSL_TEXT_SIZE + 1)?;
        if text.len() != PSL_TEXT_SIZE {
            return None;
        }
        let mut lines = Vec::with_capacity(PSL_RULES);
        let mut from = 0;
        for i in 0..=text.len() {
            if i == text.len() || text[i] == b'\n' {
                if i > from {
                    lines.push((from as u32, (i - from) as u32));
                }
                from = i + 1;
            }
        }
        (lines.len() == PSL_RULES).then_some(Table { text, lines })
    })
    .as_ref()
}

fn has_rule(t: &Table, s: &str) -> bool {
    t.lines.binary_search_by(|&(a, n)| t.text[a as usize..(a + n) as usize].cmp(s.as_bytes())).is_ok()
}

/// Lower case, no trailing dot; None for anything that is not a host name.
fn normalised(host: &str) -> Option<String> {
    let mut h = host.to_ascii_lowercase();
    if h.ends_with('.') {
        h.pop();
    }
    if h.is_empty() || h.starts_with('.') || h.contains("..") || h.contains(':') || h.starts_with('[') {
        return None;
    }
    Some(h)
}

/// How many of the name's last labels are its suffix, and how many labels it has.
fn suffix_labels(h: &str) -> (usize, usize) {
    let mut at = vec![0usize];
    for (i, c) in h.bytes().enumerate() {
        if c == b'.' {
            at.push(i + 1);
        }
    }
    let labels = at.len();
    let Some(t) = table() else { return (1, labels) };
    let mut best = 0;
    for n in 1..=labels {
        let s = &h[at[labels - n]..];
        if has_rule(t, &format!("!{s}")) {
            return (n - 1, labels);
        }
        if has_rule(t, s) {
            best = n;
        } else if n >= 2 {
            let parent = &h[at[labels - n + 1]..];
            if has_rule(t, &format!("*.{parent}")) {
                best = n;
            }
        }
    }
    (best.max(1), labels)
}

/// The last `n` labels of `h`.
fn last_labels(h: &str, n: usize) -> &str {
    let mut seen = 0;
    for (i, c) in h.bytes().enumerate().rev() {
        if c == b'.' {
            seen += 1;
            if seen == n {
                return &h[i + 1..];
            }
        }
    }
    h
}

/// "www.example.co.uk" -> "co.uk"; "" for something that is not a host name.
pub fn public_suffix(host: &str) -> String {
    let Some(h) = normalised(host) else { return String::new() };
    let (n, _) = suffix_labels(&h);
    last_labels(&h, n).to_string()
}

/// "www.example.co.uk" -> "example.co.uk"; "" for a suffix itself.
pub fn registrable_domain(host: &str) -> String {
    let Some(h) = normalised(host) else { return String::new() };
    let (n, labels) = suffix_labels(&h);
    if labels <= n {
        return String::new();
    }
    last_labels(&h, n + 1).to_string()
}

pub fn is_public_suffix(domain: &str) -> bool {
    let Some(h) = normalised(domain) else { return false };
    let (n, labels) = suffix_labels(&h);
    n >= labels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes() {
        assert!(table().is_some());
        assert_eq!(public_suffix("www.example.co.uk"), "co.uk");
        assert_eq!(registrable_domain("www.example.co.uk"), "example.co.uk");
        assert_eq!(registrable_domain("co.uk"), "");
        assert!(is_public_suffix("github.io"));
        assert!(!is_public_suffix("example.com"));
        assert_eq!(public_suffix("a.b.unknowntld"), "unknowntld");
    }
}
