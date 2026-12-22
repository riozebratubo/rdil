//! `--debug-lines` (R15, DECISIONS.md D75): which lines of the generated Rust each .dil
//! statement, binding and native body became, and the names rdilc made up, in DIL's terms.
//!
//! Rust has no `#line`, so where dilc writes directives rdilc writes a sidecar, the
//! `.dilmap` beside the generated `.rs`. The emitters do not count lines: they write
//! markers (dilc's dil_debug_lines.h), and [`finish`] takes them out once the file is
//! whole, noting the line each became:
//!
//!   `\x01S<n>`  every line from here on is .dil line n (one statement, several lines)
//!   `\x01N<n>`  the lines from here on are .dil lines n, n+1, ... (a pasted native body)
//!   `\x01C`     back to the generated file's own lines (the scaffolding)
//!
//! A blank line maps to nothing, as dilc gives it no `#line`. debugger reads the
//! map: the DAP proxy (rdil-dap) turns a .dil breakpoint into the .rs lines and a stopped
//! frame back; DILdbg's counterpart names frames, locals and bindings from it.

use super::*;
use crate::parser::type_name;

/// The map of one generated file.
#[derive(Clone, Debug, Default)]
pub struct DebugMap {
    /// (1-based .rs line, 1-based .dil line), in .rs order
    pub lines: Vec<(u32, u32)>,
    /// the components' names, as the JSON array `components`
    pub names: String,
}

impl DebugMap {
    /// The `.dilmap` JSON: `source` is the .dil and `rs` the generated file, both absolute.
    pub fn json(&self, source: &str, rs: &str) -> String {
        let mut o = String::from("{\n  \"dilmap\": 1,\n  \"rdil\": 1,\n");
        let _ = writeln!(o, "  \"source\": {},\n  \"rs\": {},", json_str(source), json_str(rs));
        o.push_str("  \"lines\": [");
        for (i, (r, d)) in self.lines.iter().enumerate() {
            if i % 16 == 0 {
                o.push_str("\n    ");
            } else {
                o.push(' ');
            }
            let _ = write!(o, "[{r}, {d}]{}", if i + 1 < self.lines.len() { "," } else { "" });
        }
        o.push_str(if self.lines.is_empty() { "],\n" } else { "\n  ],\n" });
        let _ = writeln!(o, "  \"components\": {}\n}}", self.names);
        o
    }
}

/// A JSON string literal, quotes included (dilc's json_string).
pub fn json_str(s: &str) -> String {
    let mut r = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => r.push_str("\\\""),
            '\\' => r.push_str("\\\\"),
            '\n' => r.push_str("\\n"),
            '\r' => r.push_str("\\r"),
            '\t' => r.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(r, "\\u{:04x}", c as u32);
            }
            c => r.push(c),
        }
    }
    r.push('"');
    r
}

fn blank(s: &str) -> bool {
    s.bytes().all(|b| b == b' ' || b == b'\t' || b == b'\r')
}

/// The markers out of `text`, and the line each .rs line came from. Text with no marker
/// comes back as it is.
pub fn finish(text: &str) -> (String, Vec<(u32, u32)>) {
    if !text.contains('\x01') {
        return (text.to_string(), Vec::new());
    }
    let mut out = String::with_capacity(text.len());
    let mut lines = Vec::new();
    let mut next: u32 = 1; // the number of the next line written
    let mut stmt: u32 = 0; // \x01S: every line is this .dil line
    let mut native: u32 = 0; // \x01N: the next pasted line is this one
    let mut put = |piece: &str, out: &mut String, next: &mut u32, stmt: u32, native: &mut u32| {
        if stmt > 0 && !blank(piece) {
            lines.push((*next, stmt));
        } else if *native > 0 {
            if !blank(piece) {
                lines.push((*next, *native));
            }
            *native += 1;
        }
        out.push_str(piece);
        out.push('\n');
        *next += 1;
    };
    let mut rest = text;
    while !rest.is_empty() {
        let (line, after) = match rest.find('\n') {
            Some(e) => (&rest[..e], &rest[e + 1..]),
            None => (rest, ""),
        };
        if let Some(m) = line.find('\x01') {
            // text before a marker on the same line is a line of its own
            if !blank(&line[..m]) {
                put(&line[..m], &mut out, &mut next, stmt, &mut native);
            }
            let kind = line.as_bytes().get(m + 1).copied().unwrap_or(b'C');
            let num: u32 = line[(m + 2).min(line.len())..].trim().parse().unwrap_or(0);
            match kind {
                b'S' => {
                    stmt = num;
                    native = 0;
                }
                b'N' => {
                    stmt = 0;
                    native = num;
                }
                _ => {
                    stmt = 0;
                    native = 0;
                }
            }
        } else {
            put(line, &mut out, &mut next, stmt, &mut native);
        }
        rest = after;
    }
    if !text.ends_with('\n') && out.ends_with('\n') {
        out.pop();
    }
    (out, lines)
}

impl Emitter<'_> {
    pub(super) fn dl_at(&self, line: i32) -> String {
        if self.opt.debug_lines && line > 0 { format!("\x01S{line}\n") } else { String::new() }
    }

    pub(super) fn dl_native(&self, line: i32) -> String {
        if self.opt.debug_lines && line > 0 { format!("\x01N{line}\n") } else { String::new() }
    }

    pub(super) fn dl_back(&self) -> String {
        if self.opt.debug_lines { "\x01C\n".to_string() } else { String::new() }
    }

    /// The .dil line a slot's recompute stands for: an element's binding, or a property's
    /// (dilc's slot_line).
    pub(super) fn slot_line(&self, s: &Slot) -> i32 {
        if let Some((e, a)) = s.assign {
            let a = &self.el(e).props[a as usize];
            if a.value.is_some() && a.loc.file == 0 {
                return a.loc.line;
            }
            return 0;
        }
        if s.is_prop && s.derived && s.state_ov < 0
            && let Some(p) = s.prop.map(|r| crate::sema::members::prop_decl(self.f, r))
                && p.loc.file == 0 {
                    return p.loc.line;
                }
        0
    }

    fn locals_json(body: &Body, params: &[String]) -> String {
        let mut v: Vec<String> = body.locals.iter().enumerate().map(|(i, l)| format!("{{\"rust\": {}, \"name\": {}}}", json_str(&Self::local_name(i as i32, &l.name)), json_str(&l.name))).collect();
        for p in params {
            let rust = format!("p_{}", snake(p).trim_start_matches("r#"));
            v.push(format!("{{\"rust\": {}, \"name\": {}, \"param\": true}}", json_str(&rust), json_str(p)));
        }
        format!("[{}]", v.join(", "))
    }

    /// The names of this file's components (dilc's dilmap(): elements, properties,
    /// functions, handlers and bindings), as a JSON array.
    pub(super) fn dilmap_names(&self) -> String {
        let mut comps = Vec::new();
        for info in self.infos {
            let Some(cid) = info.comp else { continue };
            let c = &self.f.components[cid.idx()];
            if c.imported {
                continue;
            }
            let name = &c.name;
            let elem_name = |e: &Element| if e.id.is_empty() { e.kind.clone() } else { e.id.clone() };
            let mut o = String::new();
            let _ = writeln!(o, "    {{\n      \"name\": {},\n      \"rust\": {},\n      \"line\": {},", json_str(name), json_str(name), c.loc.line);
            let els: Vec<String> = info
                .elements
                .iter()
                .map(|&id| self.el(id))
                .filter(|e| !e.var.is_empty())
                .map(|e| {
                    let kind = e.instance_of.map_or(e.kind.clone(), |i| self.f.components[i.idx()].name.clone());
                    format!(
                        "        {{\"rust\": {}, \"name\": {}, \"kind\": {}, \"id\": {}, \"line\": {}{}}}",
                        json_str(&self.var(e)),
                        json_str(&elem_name(e)),
                        json_str(&kind),
                        json_str(&e.id),
                        e.loc.line,
                        if e.owning_repeat.is_some() { ", \"in_block\": true" } else { "" }
                    )
                })
                .collect();
            let _ = writeln!(o, "      \"elements\": [{}],", if els.is_empty() { String::new() } else { format!("\n{}\n      ", els.join(",\n")) });
            let props: Vec<String> = c
                .props
                .iter()
                .map(|p| {
                    format!(
                        "        {{\"name\": {}, \"rust\": {}, \"type\": {}, \"line\": {}{}{}}}",
                        json_str(&p.name),
                        json_str(self.prop_field(&p.name).trim_start_matches("r#")),
                        json_str(&type_name(&p.ty)),
                        p.loc.line,
                        if p.readonly { ", \"readonly\": true" } else { "" },
                        if p.is_alias { ", \"alias\": true" } else { "" }
                    )
                })
                .collect();
            let _ = writeln!(o, "      \"properties\": [{}],", if props.is_empty() { String::new() } else { format!("\n{}\n      ", props.join(",\n")) });
            let funcs: Vec<String> = c
                .funcs
                .iter()
                .map(|fd| {
                    let ps: Vec<String> = if fd.is_native { Vec::new() } else { fd.params.iter().map(|p| p.name.clone()).collect() };
                    format!(
                        "        {{\"rust\": {}, \"name\": {}, \"line\": {}, \"locals\": {}}}",
                        json_str(&format!("{name}::fn_{}", snake(&fd.name).trim_start_matches("r#"))),
                        json_str(&fd.name),
                        fd.loc.line,
                        Self::locals_json(&fd.body, &ps)
                    )
                })
                .collect();
            let _ = writeln!(o, "      \"functions\": [{}],", if funcs.is_empty() { String::new() } else { format!("\n{}\n      ", funcs.join(",\n")) });
            let mut hs = Vec::new();
            for &id in info.elements.iter().chain(&info.repeats) {
                let e = self.el(id);
                for h in &e.handlers {
                    if h.index < 0 {
                        continue;
                    }
                    let ps: Vec<String> = if h.is_native {
                        Vec::new()
                    } else {
                        h.signal_of.map(|r| crate::sema::members::callback_decl(self.f, r).params.iter().filter(|p| !p.name.is_empty()).map(|p| p.name.clone()).collect()).unwrap_or_default()
                    };
                    hs.push(format!(
                        "        {{\"rust\": {}, \"name\": {}, \"line\": {}, \"locals\": {}}}",
                        json_str(&format!("{name}::h{}", h.index)),
                        json_str(&format!("{}.{}", elem_name(e), h.name)),
                        h.loc.line,
                        Self::locals_json(&h.body, &ps)
                    ));
                }
            }
            let _ = writeln!(o, "      \"handlers\": [{}],", if hs.is_empty() { String::new() } else { format!("\n{}\n      ", hs.join(",\n")) });
            let mut bs = Vec::new();
            for s in &info.slots {
                let line = self.slot_line(s);
                if line <= 0 {
                    continue;
                }
                let bname = match (s.assign, s.prop) {
                    (Some((e, a)), _) => format!("{}.{}", elem_name(self.el(e)), self.el(e).props[a as usize].name),
                    (None, Some(p)) => crate::sema::members::prop_decl(self.f, p).name.clone(),
                    _ => self.slot_id(s, info),
                };
                bs.push(format!("        {{\"name\": {}, \"line\": {line}, \"level\": {}}}", json_str(&bname), s.level));
            }
            let _ = write!(o, "      \"bindings\": [{}]\n    }}", if bs.is_empty() { String::new() } else { format!("\n{}\n      ", bs.join(",\n")) });
            comps.push(o);
        }
        if comps.is_empty() { "[]".to_string() } else { format!("[\n{}\n  ]", comps.join(",\n")) }
    }
}

/// [`emit`] with `--debug-lines`: the Rust, and the map of it ([`DebugMap::json`] makes
/// the `.dilmap`). Without `opt.debug_lines` the map is empty.
pub fn emit_debug(f: &File, infos: &[Info], opt: &EmitOptions) -> Result<(String, DebugMap), Vec<String>> {
    let e = new_emitter(f, infos, opt);
    let text = shared_lookups::steps(&shared_lookups::share(&user_types::restore_strings(&e.run())));
    let names = if opt.debug_lines { e.dilmap_names() } else { "[]".to_string() };
    let missing = e.missing.into_inner();
    if !missing.is_empty() {
        return Err(missing);
    }
    let (text, lines) = finish(&text);
    Ok((text, DebugMap { lines, names }))
}
