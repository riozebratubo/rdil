//! The `native { }` blocks of a .dil file: found (their braces matched over the C++
//! inside, strings and comments skipped) and replaced by their Rust. Nothing else of the
//! file changes (R17: the .dil is copied as it is).

/// A `native { .. }` block.
#[derive(Clone, Debug)]
pub struct Block {
    /// the line (1-based) of its `{`
    pub open_line: u32,
    /// the line of its `}`
    pub close_line: u32,
    /// byte offset just past `{`
    pub start: usize,
    /// byte offset of `}`
    pub end: usize,
    /// a file-level block (`native {` starting a line outside any component)
    pub file_level: bool,
    /// the indentation of the line it opens on
    pub indent: String,
}

fn line_of(text: &str, at: usize) -> u32 {
    text[..at].bytes().filter(|&b| b == b'\n').count() as u32 + 1
}

/// The `}` matching a C++ block whose `{` is just before `from`.
fn cxx_close(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 1;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            b'"' | b'\'' => {
                let q = b[i];
                // R"(...)" raw strings
                if q == b'"' && i > 0 && b[i - 1] == b'R' {
                    let open = i + 1;
                    let delim_end = b[open..].iter().position(|&c| c == b'(').map(|p| open + p)?;
                    let delim = &b[open..delim_end];
                    let mut j = delim_end + 1;
                    while j < b.len() {
                        if b[j] == b')' && b[j + 1..].starts_with(delim) && b.get(j + 1 + delim.len()) == Some(&b'"') {
                            break;
                        }
                        j += 1;
                    }
                    i = j + delim.len() + 2;
                    continue;
                }
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Every `native {` block of a .dil text, in order.
pub fn blocks(text: &str) -> Vec<Block> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            b'"' | b'\'' | b'`' => {
                let q = b[i];
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'n' if text[i..].starts_with("native") && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) => {
                let mut j = i + 6;
                while j < b.len() && (b[j] == b' ' || b[j] == b'\t' || b[j] == b'\r' || b[j] == b'\n') {
                    j += 1;
                }
                if b.get(j) == Some(&b'{') && !b.get(i + 6).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
                    let Some(end) = cxx_close(b, j + 1) else { break };
                    let ls = text[..i].rfind('\n').map_or(0, |p| p + 1);
                    let indent: String = text[ls..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
                    let starts_line = text[ls..i].trim().is_empty();
                    out.push(Block { open_line: line_of(text, j), close_line: line_of(text, end), start: j + 1, end, file_level: depth == 0 && starts_line, indent });
                    i = end + 1;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The text with each block's contents replaced (by block index).
pub fn replace(text: &str, blocks: &[Block], with: &[(usize, String)]) -> String {
    let mut out = String::new();
    let mut at = 0;
    let mut sorted: Vec<&(usize, String)> = with.iter().collect();
    sorted.sort_by_key(|(i, _)| blocks[*i].start);
    for (i, body) in sorted {
        let bl = &blocks[*i];
        out.push_str(&text[at..bl.start]);
        out.push_str(body);
        at = bl.end;
    }
    out.push_str(&text[at..]);
    out
}

/// A property's `bind "<C++ expression>"`: the component it is in and its string's
/// contents (byte range inside the quotes).
#[derive(Clone, Debug)]
pub struct Bind {
    pub comp: String,
    pub start: usize,
    pub end: usize,
    pub line: u32,
}

/// Every `bind "..."` of a .dil text, with its component, in order.
pub fn binds(text: &str) -> Vec<Bind> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut comp = String::new();
    let mut i = 0;
    let natives = blocks(text);
    while i < b.len() {
        // (a native block's C++ is not .dil)
        if let Some(nb) = natives.iter().find(|n| n.start == i) {
            i = nb.end;
            continue;
        }
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
                continue;
            }
            b'"' | b'\'' | b'`' => {
                let q = b[i];
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                continue;
            }
            b'{' => {
                if depth == 0 {
                    // `Name : Base {` -- the component this opens
                    let ls = text[..i].rfind('\n').map_or(0, |p| p + 1);
                    let head = text[ls..i].trim();
                    if let Some((n, _)) = head.split_once(':') {
                        comp = n.trim().to_string();
                    }
                }
                depth += 1;
            }
            b'}' => depth -= 1,
            b'b' if depth > 0 && text[i..].starts_with("bind") && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) => {
                let mut j = i + 4;
                while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                    j += 1;
                }
                if b.get(j) == Some(&b'"') && j > i + 4 {
                    let s = j + 1;
                    let mut e = s;
                    while e < b.len() && b[e] != b'"' {
                        if b[e] == b'\\' {
                            e += 1;
                        }
                        e += 1;
                    }
                    out.push(Bind { comp: comp.clone(), start: s, end: e, line: line_of(text, i) });
                    i = e + 1;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The property a `bind "..."` (its string starting at `at`) belongs to: the name after
/// `property <type>` on its line.
pub fn bind_property(text: &str, at: usize) -> Option<String> {
    let ls = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let line = &text[ls..at];
    let rest = line.trim_start().strip_prefix("readonly ").unwrap_or(line.trim_start());
    let rest = rest.strip_prefix("persist ").unwrap_or(rest);
    let rest = rest.strip_prefix("property ")?;
    // the type (may hold <..>), then the name
    let mut depth = 0;
    let mut i = 0;
    let b = rest.as_bytes();
    while i < b.len() {
        match b[i] {
            b'<' => depth += 1,
            b'>' => depth -= 1,
            b' ' | b'\t' if depth == 0 => break,
            _ => {}
        }
        i += 1;
    }
    let name: String = rest[i..].trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
    (!name.is_empty()).then_some(name)
}

/// Replaces byte ranges (sorted or not, not overlapping) of `text`.
pub fn splice(text: &str, ranges: &[(usize, usize, String)]) -> String {
    let mut r: Vec<&(usize, usize, String)> = ranges.iter().collect();
    r.sort_by_key(|x| x.0);
    let mut out = String::new();
    let mut at = 0;
    for (s, e, t) in r {
        out.push_str(&text[at..*s]);
        out.push_str(t);
        at = *e;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_binds() {
        let t = "native { int x = bind_me(\"q\"); }\nA : Item {\n    property int n: 0 bind \"app::state.frames\"\n    function f() native { bind(\"x\"); }\n}\nB : Item {\n    property int m bind \"(int)dil::x()\"\n}\n";
        let bs = binds(t);
        assert_eq!(bs.len(), 2);
        assert_eq!(bs[0].comp, "A");
        assert_eq!(&t[bs[0].start..bs[0].end], "app::state.frames");
        assert_eq!(bs[1].comp, "B");
        assert_eq!(&t[bs[1].start..bs[1].end], "(int)dil::x()");
    }

    #[test]
    fn finds_blocks() {
        let t = "native {\n#include \"a.h\"\n}\n\nA : Item {\n    function f() native { g(\"}\"); /* } */ }\n    function h(x: int) native {\n        if (x) { y('}'); }\n    }\n}\n";
        let bs = blocks(t);
        assert_eq!(bs.len(), 3);
        assert!(bs[0].file_level);
        assert!(!bs[1].file_level);
        assert_eq!(&t[bs[1].start..bs[1].end], " g(\"}\"); /* } */ ");
        assert_eq!(bs[2].open_line, 7);
        assert_eq!(bs[2].close_line, 9);
        let r = replace(t, &bs, &[(1, " rust(); ".into())]);
        assert!(r.contains("function f() native { rust(); }"));
    }
}
