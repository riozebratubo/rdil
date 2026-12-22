//! A .dil file's lines with their colours, for the CodeView (DIL's dildbg_text.cpp, its
//! language rules in short): comments, strings, numbers, DIL's words, element kinds and
//! the bodies of `native { }` blocks (Rust in rdil) as plain text.

use crate::code_view::{CodeLine, CodeSpan};
use rdil_ui::values::Color;

const KEYWORDS: &[&str] = &[
    "property", "readonly", "required", "persist", "default", "alias", "function", "signal", "callback", "enum", "struct", "global",
    "import", "native", "type", "object", "element", "let", "var", "const", "if", "else", "for", "in", "while", "do", "switch", "case",
    "return", "break", "continue", "true", "false", "null", "id", "states", "transitions", "reads", "on", "animate",
];

struct Palette {
    comment: Color,
    string: Color,
    number: Color,
    keyword: Color,
    kind: Color,
}

fn palette(dark: bool) -> Palette {
    // 0xAABBGGRR
    if dark {
        Palette { comment: Color::new(0xFF55996A), string: Color::new(0xFF7891CE), number: Color::new(0xFFA8CEB5), keyword: Color::new(0xFFD69C56), kind: Color::new(0xFFB0C94E) }
    } else {
        Palette { comment: Color::new(0xFF008000), string: Color::new(0xFF1515A3), number: Color::new(0xFF588609), keyword: Color::new(0xFFFF0000), kind: Color::new(0xFF91AB26) }
    }
}

/// The text as CodeView's lines.
pub fn lines(text: &str, dark: bool) -> Vec<CodeLine> {
    let p = palette(dark);
    let mut out = Vec::new();
    let mut in_block_comment = false;
    let mut native_depth: i32 = 0; // inside `native { }`: the braces still open
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let chars: Vec<char> = line.chars().collect();
        let mut spans = Vec::new();
        let mut i = 0;
        let span = |spans: &mut Vec<CodeSpan>, start: usize, len: usize, color: Color| spans.push(CodeSpan { start: start as i32, length: len as i32, color });
        while i < chars.len() {
            let c = chars[i];
            if in_block_comment {
                let st = i;
                while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                    i += 1;
                }
                if i < chars.len() {
                    i += 2;
                    in_block_comment = false;
                }
                span(&mut spans, st, i - st, p.comment);
                continue;
            }
            if c == '/' && chars.get(i + 1) == Some(&'/') {
                span(&mut spans, i, chars.len() - i, p.comment);
                break;
            }
            if c == '/' && chars.get(i + 1) == Some(&'*') {
                in_block_comment = true;
                continue;
            }
            if native_depth > 0 {
                // Rust: its strings coloured, its braces counted, the rest plain
                if c == '"' {
                    let st = i;
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        if chars[i] == '\\' {
                            i += 1;
                        }
                        i += 1;
                    }
                    i = (i + 1).min(chars.len());
                    span(&mut spans, st, i - st, p.string);
                    continue;
                }
                if c == '{' {
                    native_depth += 1;
                } else if c == '}' {
                    native_depth -= 1;
                }
                i += 1;
                continue;
            }
            if c == '"' || c == '\'' || c == '`' {
                let st = i;
                i += 1;
                while i < chars.len() && chars[i] != c {
                    if chars[i] == '\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(chars.len());
                span(&mut spans, st, i - st, p.string);
                continue;
            }
            if c.is_ascii_digit() {
                let st = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.') {
                    i += 1;
                }
                span(&mut spans, st, i - st, p.number);
                continue;
            }
            if c.is_alphabetic() || c == '_' {
                let st = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let w: String = chars[st..i].iter().collect();
                if KEYWORDS.contains(&w.as_str()) {
                    span(&mut spans, st, i - st, p.keyword);
                    if w == "native" {
                        // the block after it is foreign
                        let mut j = i;
                        while j < chars.len() && chars[j] == ' ' {
                            j += 1;
                        }
                        if chars.get(j) == Some(&'{') {
                            native_depth = 1;
                            i = j + 1;
                        }
                    }
                } else if w.chars().next().is_some_and(char::is_uppercase) {
                    span(&mut spans, st, i - st, p.kind);
                }
                continue;
            }
            i += 1;
        }
        out.push(CodeLine { text: line.to_string(), spans });
    }
    out
}
