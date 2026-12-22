//! Passes over the finished text that share what its lines repeat (DECISIONS D94): one look-up
//! for neighbouring writes to the same element ([`share`]), a level of `flush` as a table
//! ([`steps`]).
//!
//! Where a component is built, rdilc writes a line a property: `cx.tree.n(self.n4).w_mode = ..;`,
//! `cx.tree.n(self.n4).h_mode = ..;`. Each finds the element again, a call apiece. [`share`] runs
//! over the finished text and gives a run of such lines one look-up, a line staying a line (the
//! `.dilmap` of `--debug-lines` counts them):
//!
//! ```text
//! { let dil_at = cx.tree.n(self.n4); dil_at.w_mode = ..;
//! dil_at.h_mode = ..; }
//! ```

/// `cx.tree.n(self.n4).w_mode = v;` as (indent, `cx.tree.n(self.n4)`, `w_mode`, `v`); None for any
/// other line, and for one whose value is not a plain one: it could read the tree, which the
/// look-up holds for the run.
fn write_of(line: &str) -> Option<(&str, &str, &str, &str)> {
    let body = line.trim_start();
    let indent = &line[..line.len() - body.len()];
    let rest = body.strip_prefix("cx.tree.")?;
    let open = rest.find('(')?;
    if !matches!(&rest[..open], "n" | "txt" | "area" | "layout" | "timer" | "edit") {
        return None;
    }
    let close = open + rest[open..].find(')')?;
    if rest[open + 1..close].contains('(') {
        return None;
    }
    let (field, value) = rest[close + 1..].strip_prefix('.')?.strip_suffix(';')?.split_once(" = ")?;
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if !field.chars().all(plain) || value.contains("cx") || value.contains(';') || value.contains("self") {
        return None;
    }
    Some((indent, &body[..body.len() - rest.len() + close + 1], field, value))
}

/// `"text"`, one literal and nothing after it.
pub(super) fn is_literal(s: &str) -> bool {
    let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else { return false };
    let mut escaped = false;
    for c in inner.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => return false,
            _ => {}
        }
    }
    !escaped
}

/// `place = value`, or the shared call that does it: a literal text's (`put_str`).
fn written(place: &str, value: &str) -> String {
    match value.strip_prefix("String::from(").and_then(|v| v.strip_suffix(')')).filter(|v| is_literal(v)) {
        Some(text) => format!("rdil_ui::generated::put_str(&mut {place}, {text});"),
        None => format!("{place} = {value};"),
    }
}

/// A whole line that writes a literal text into a field of the component or of an element.
fn text_write(line: &str) -> Option<String> {
    let body = line.trim_start();
    let (place, value) = body.strip_suffix(';')?.split_once(" = ")?;
    let plain = place.starts_with("self.") || place.starts_with("cx.tree.");
    if !plain || !place.chars().all(|c| c.is_ascii_alphanumeric() || "_.()[]".contains(c)) || !value.starts_with("String::from(") {
        return None;
    }
    Some(format!("{}{}", &line[..line.len() - body.len()], written(place, value)))
}

pub fn share(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut lines = text.split('\n').peekable();
    // the element the run in hand is on
    let mut held: Option<(&str, &str)> = None;
    while let Some(line) = lines.next() {
        match write_of(line) {
            Some((indent, at, field, value)) => {
                let goes_on = lines.peek().and_then(|l| write_of(l)).is_some_and(|n| (n.0, n.1) == (indent, at));
                match (held, goes_on) {
                    (None, false) => out.push_str(&text_write(line).unwrap_or_else(|| line.to_string())),
                    (None, true) => {
                        out.push_str(&format!("{indent}{{ let dil_at = {at}; {}", written(&format!("dil_at.{field}"), value)));
                        held = Some((indent, at));
                    }
                    (Some(_), true) => out.push_str(&format!("{indent}{}", written(&format!("dil_at.{field}"), value))),
                    (Some(_), false) => {
                        out.push_str(&format!("{indent}{} }}", written(&format!("dil_at.{field}"), value)));
                        held = None;
                    }
                }
            }
            None => out.push_str(&text_write(line).unwrap_or_else(|| line.to_string())),
        }
        if lines.peek().is_some() {
            out.push('\n');
        }
    }
    out
}

/// A level of `flush` as steps: each `if self.dirty.test(SLOT) { .. }` an arm of one match, its
/// slots in a table (`next_of`) walked in the order written, so what runs and when is the same. A
/// test was ~17 bytes of x86-64 (6,165 of them in an app), an arm is ~11. A line stays a
/// line. A level with anything else at its top, or only a few tests, is left as it is.
pub fn steps(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let (mut i, mut inside) = (0, false);
    while i < lines.len() {
        let l = lines[i];
        if l.starts_with("    fn flush(&mut self") {
            inside = true;
        } else if l == "    }" {
            inside = false;
        }
        let opens = inside && l.starts_with("            ") && l.trim_start().ends_with(" => {") && !l.starts_with("             ");
        if opens && let Some(end) = (i + 1..lines.len()).find(|&e| lines[e] == "            }") {
            const TEST: &str = "                if self.dirty.test(";
            let (mut slots, mut body, mut at, mut ok) = (Vec::new(), Vec::new(), i + 1, true);
            while at < end {
                let Some((slot, rest)) = lines[at].strip_prefix(TEST).and_then(|r| r.split_once(')')) else {
                    ok = lines[at].trim().is_empty();
                    if !ok { break; }
                    body.push(lines[at].to_string());
                    at += 1;
                    continue;
                };
                let Some(close) = (at + 1..end).find(|&e| lines[e] == "                }") else { ok = false; break };
                let head = match rest.strip_prefix(" && ") {
                    Some(more) => format!("if {more}"),
                    None if rest == " {" => "{".to_string(),
                    None => { ok = false; break }
                };
                // Indentation alone can be fooled: a function's body inlined into a
                // binding is not re-indented. A block whose braces do not balance
                // was cut in the wrong place, and the level is left as it is.
                let depth: isize = lines[at..=close].iter().flat_map(|s| s.chars()).map(|c| match c { '{' => 1, '}' => -1, _ => 0 }).sum();
                if depth != 0 { ok = false; break }
                body.push(format!("                {} => {head}", slots.len()));
                slots.push(format!("{slot} as u16"));
                body.extend(lines[at + 1..=close].iter().map(|s| s.to_string()));
                at = close + 1;
            }
            if ok && slots.len() >= 6 {
                out.push(format!("{l} static STEPS: [u16; {}] = [{}]; let mut dil_at = 0; while let Some(dil_i) = self.dirty.next_of(&STEPS, dil_at) {{ dil_at = dil_i + 1; match dil_i {{", slots.len(), slots.join(", ")));
                out.extend(body);
                out.push("            _ => {} } } }".to_string());
                i = end + 1;
                continue;
            }
        }
        out.push(l.to_string());
        i += 1;
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn a_run_shares_its_look_up_and_keeps_its_lines() {
        let text = "    cx.tree.n(self.a).w_mode = X;\n    cx.tree.n(self.a).h_mode = Y;\n    cx.tree.n(self.b).h_mode = Y;\n";
        assert_eq!(share(text), "    { let dil_at = cx.tree.n(self.a); dil_at.w_mode = X;\n    dil_at.h_mode = Y; }\n    cx.tree.n(self.b).h_mode = Y;\n");
    }

    #[test]
    fn a_literal_text_is_put() {
        let text = "  self.title = String::from(\"a \\\" b\");\n  let x = String::from(\"c\");\n  self.t = String::from(\"a\") + &String::from(\"b\");\n";
        assert_eq!(share(text), "  rdil_ui::generated::put_str(&mut self.title, \"a \\\" b\");\n  let x = String::from(\"c\");\n  self.t = String::from(\"a\") + &String::from(\"b\");\n");
    }

    #[test]
    fn what_could_read_the_tree_is_left() {
        let text = "cx.tree.n(self.a).w_off = cx.tree.n(self.b).w_off;\ncx.tree.n(self.a).visible = { App::on(cx) };\nif x { cx.tree.n(self.a).clip = true; }\n";
        assert_eq!(share(text), text);
    }

    #[test]
    fn a_level_is_steps_in_its_order() {
        let test = |slot: &str, rest: &str| format!("                if self.dirty.test({slot}){rest} {{\n                    x{slot};\n                }}\n");
        let level = |body: &str| format!("    fn flush(&mut self) {{\n        match level {{\n            0 => {{\n{body}            }}\n            _ => {{}}\n        }}\n    }}\n");
        let six = ["C", "A", "B", "A", "D", "E"].iter().map(|s| test(s, if *s == "B" { " && on" } else { "" })).collect::<String>();
        let text = level(&six);
        let made = super::steps(&text);
        assert_eq!(made.lines().count(), text.lines().count());
        assert!(made.contains("[C as u16, A as u16, B as u16, A as u16, D as u16, E as u16]"));
        assert!(made.contains("                2 => if on {\n                    xB;\n                }\n                3 => {\n"));
        // something else at the top of the level, or few tests: as it was
        let other = level(&format!("{six}                y;\n"));
        assert_eq!(super::steps(&other), other);
        let few = level(&test("A", ""));
        assert_eq!(super::steps(&few), few);
    }
}
