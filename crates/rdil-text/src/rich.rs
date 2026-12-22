//! The rich-text subset (DIL's dil_rich_parse.cpp and dil_rich_md.cpp): `<b>`, `<i>`, `<u>`,
//! `<s>`, `<font color size>`, `<a>`, `<br>` and the usual entities, turned into a plain
//! string and the runs of look over it; and Markdown turned into that subset
//! (Text.MarkdownText). Shared by rdilc, which parses markup written as a literal at build
//! time, and the runtime, which parses a built one: the same code both sides (DECISIONS D14).
//!
//! Positions are byte offsets into the plain string, as DIL's are.

/// One run of the plain string with a look of its own. -1 is "as the element has it", which
/// is what nesting leaves alone; `px` 0 and `has_color` false mean the same for those two.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub from: u32,
    pub to: u32,
    pub bold: i8,
    pub italic: i8,
    pub px: f32,
    /// packed 0xAABBGGRR, as everything else is
    pub color: u32,
    pub has_color: bool,
    /// `<font size="+2">`: a size relative to the element's, as a factor (1.4); 0 is none.
    pub scale: f32,
    /// Inside `<a href="...">`: the index of its address in the links parse() gave back.
    pub link: i16,
    /// `<u>`; `<s>` or `<del>`. A link is underlined as well.
    pub underline: i8,
    pub strike: i8,
}

impl Default for Run {
    /// "as the element has it" throughout: the -1s and the zeros.
    fn default() -> Self {
        Run { from: 0, to: 0, bold: -1, italic: -1, px: 0.0, color: 0, has_color: false, scale: 0.0, link: -1, underline: -1, strike: -1 }
    }
}

/// What parse() gives back: the plain text, its runs, and every `<a href>`'s address.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    pub plain: String,
    pub runs: Vec<Run>,
    pub links: Vec<String>,
}

fn starts(s: &[u8], word: &str) -> bool {
    s.len() >= word.len() && s.iter().zip(word.bytes()).all(|(a, b)| a.eq_ignore_ascii_case(&b))
}

/// 0xAABBGGRR, which is the layout every colour in DIL is packed in.
fn packed(r: u8, g: u8, b: u8, a: u8) -> u32 {
    (a as u32) << 24 | (b as u32) << 16 | (g as u32) << 8 | r as u32
}

fn hex_digit(c: u8) -> Option<u32> {
    (c as char).to_digit(16)
}

/// #rgb, #rrggbb and #aarrggbb, plus the handful of names markup actually uses.
fn parse_color(s: &[u8]) -> Option<u32> {
    if s.first() == Some(&b'#') {
        let n = s.len() - 1;
        let mut v = [0u32; 8];
        for i in 0..n.min(8) {
            v[i] = hex_digit(s[i + 1])?;
        }
        let b = |i: usize| (v[i] * 16 + v[i + 1]) as u8;
        return match n {
            3 => Some(packed((v[0] * 17) as u8, (v[1] * 17) as u8, (v[2] * 17) as u8, 255)),
            6 => Some(packed(b(0), b(2), b(4), 255)),
            8 => Some(packed(b(2), b(4), b(6), b(0))),
            _ => None,
        };
    }
    const NAMES: [(&str, u8, u8, u8); 12] = [
        ("black", 0, 0, 0),
        ("white", 255, 255, 255),
        ("red", 255, 0, 0),
        ("green", 0, 128, 0),
        ("blue", 0, 0, 255),
        ("gray", 128, 128, 128),
        ("grey", 128, 128, 128),
        ("yellow", 255, 255, 0),
        ("orange", 255, 165, 0),
        ("silver", 192, 192, 192),
        ("cyan", 0, 255, 255),
        ("magenta", 255, 0, 255),
    ];
    NAMES.iter().find(|n| n.0.as_bytes() == s).map(|n| packed(n.1, n.2, n.3, 255))
}

fn append_utf8(out: &mut Vec<u8>, cp: u32) {
    match char::from_u32(cp) {
        Some(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        None => out.extend_from_slice("\u{FFFD}".as_bytes()),
    }
}

/// C's atof on what a size attribute holds: the longest number at its front, 0 for none.
fn atof(s: &[u8]) -> f64 {
    let at = |k: usize| s.get(k).copied().unwrap_or(0);
    let mut i = 0;
    while matches!(at(i), b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r') {
        i += 1;
    }
    let start = i;
    if at(i) == b'-' || at(i) == b'+' {
        i += 1;
    }
    let mut digits = false;
    while at(i).is_ascii_digit() {
        i += 1;
        digits = true;
    }
    if at(i) == b'.' {
        i += 1;
        while at(i).is_ascii_digit() {
            i += 1;
            digits = true;
        }
    }
    if !digits {
        return 0.0;
    }
    if (at(i) == b'e' || at(i) == b'E') && (at(i + 1).is_ascii_digit() || ((at(i + 1) == b'-' || at(i + 1) == b'+') && at(i + 2).is_ascii_digit())) {
        i += 2;
        while at(i).is_ascii_digit() {
            i += 1;
        }
    }
    std::str::from_utf8(&s[start..i]).ok().and_then(rdil_sys::parse_f64).unwrap_or(0.0)
}

/// The look in force, which nesting pushes and popping restores.
#[derive(Clone, Copy)]
struct Look {
    bold: i8,
    italic: i8,
    px: f32,
    color: u32,
    has_color: bool,
    scale: f32,
    link: i16,
    underline: i8,
    strike: i8,
}

impl Look {
    const NONE: Look = Look { bold: -1, italic: -1, px: 0.0, color: 0, has_color: false, scale: 0.0, link: -1, underline: -1, strike: -1 };

    fn plain(&self) -> bool {
        self.bold < 0 && self.italic < 0 && self.px <= 0.0 && !self.has_color && self.scale <= 0.0 && self.link < 0 && self.underline < 0 && self.strike < 0
    }
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

/// The next attribute of a tag from `a` on: name="value", name='value', name=value or a bare
/// name, and `a` moved past it. Walked one attribute at a time, so a name is never found
/// inside another or inside a quoted value. (name start, name length, value)
fn next_attribute(s: &[u8], a: &mut usize, gt: usize) -> Option<(usize, usize, Vec<u8>)> {
    while *a < gt && (is_space(s[*a]) || s[*a] == b'/') {
        *a += 1;
    }
    if *a >= gt {
        return None;
    }
    let name = *a;
    while *a < gt && !is_space(s[*a]) && s[*a] != b'=' && s[*a] != b'/' {
        *a += 1;
    }
    let name_len = *a - name;
    let mut eq = *a;
    while eq < gt && is_space(s[eq]) {
        eq += 1;
    }
    if eq >= gt || s[eq] != b'=' {
        return Some((name, name_len, Vec::new())); // a bare name
    }
    eq += 1;
    while eq < gt && is_space(s[eq]) {
        eq += 1;
    }
    let mut quote = 0u8;
    if eq < gt && (s[eq] == b'"' || s[eq] == b'\'') {
        quote = s[eq];
        eq += 1;
    }
    let mut v = eq;
    while v < gt && if quote != 0 { s[v] != quote } else { !is_space(s[v]) } {
        v += 1;
    }
    let value = s[eq..v].to_vec();
    *a = if v < gt && quote != 0 { v + 1 } else { v };
    Some((name, name_len, value))
}

fn is_name(s: &[u8], name: usize, len: usize, word: &str) -> bool {
    word.len() == len && starts(&s[name..name + len], word)
}

/// An address as written in an attribute, with the entities markup escapes it with turned
/// back.
fn unescape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'&'
            && let Some(semi) = s[i..].iter().position(|&c| c == b';').map(|p| p + i)
        {
            let c = match &s[i + 1..semi] {
                b"amp" => b'&',
                b"lt" => b'<',
                b"gt" => b'>',
                b"quot" => b'"',
                b"apos" => b'\'',
                _ => 0,
            };
            if c != 0 {
                out.push(c);
                i = semi + 1;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    out
}

fn text(v: Vec<u8>) -> String {
    String::from_utf8(v).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Markup in, plain text and its runs out. Anything the subset does not know -- another
/// tag, an entity that is not one of the usual ones -- is dropped rather than shown.
/// `keep_links`: every `<a href>`'s address is kept, in order, and a run's `link` indexes
/// them; without, a link is still one to look at (link 0) with nowhere kept to go.
// (close_run! sets run_from where the parse then sets it again, as DIL's lambda does)
#[allow(unused_assignments)]
pub fn parse(markup: &str, keep_links: bool) -> Parsed {
    let s = markup.as_bytes();
    let end = s.len();
    let mut out: Vec<u8> = Vec::new();
    let mut runs = Vec::new();
    let mut links: Vec<String> = Vec::new();
    if s.is_empty() {
        return Parsed::default();
    }
    // What each open tag changed, and which tag it was: a closing tag goes back to before its
    // own opening, and one that closes nothing open is ignored (review 2026-11-02h).
    let mut stack: Vec<(Look, u8)> = Vec::new();
    // How many of each kind are open (review 2026-11-16).
    let mut open_count = [0u32; 128];
    let mut now = Look::NONE;
    let mut run_from = 0usize;

    macro_rules! close_run {
        () => {{
            if out.len() > run_from && !now.plain() {
                runs.push(Run {
                    from: run_from as u32,
                    to: out.len() as u32,
                    bold: now.bold,
                    italic: now.italic,
                    px: now.px,
                    color: now.color,
                    has_color: now.has_color,
                    scale: now.scale,
                    link: now.link,
                    underline: now.underline,
                    strike: now.strike,
                });
            }
            run_from = out.len();
        }};
    }
    let open_tag = |stack: &mut Vec<(Look, u8)>, open_count: &mut [u32; 128], now: &Look, kind: u8| {
        stack.push((*now, kind));
        open_count[(kind & 127) as usize] += 1;
    };
    let close_tag = |stack: &mut Vec<(Look, u8)>, open_count: &mut [u32; 128], now: &mut Look, kind: u8| {
        if open_count[(kind & 127) as usize] == 0 {
            return;
        }
        for j in (0..stack.len()).rev() {
            let k = stack[j].1;
            open_count[(k & 127) as usize] -= 1; // closed with it, or it
            if k == kind {
                *now = stack[j].0;
                stack.truncate(j);
                return;
            }
        }
    };

    let mut i = 0usize;
    // the first '>' at or after a '<' asked about, or `end`
    let (mut next_gt, mut gt_known) = (0usize, false);
    while i < end {
        if s[i] == b'&' {
            let mut semi = i + 1;
            while semi < end && semi < i + 12 && s[semi] != b';' {
                semi += 1;
            }
            if semi < end && s[semi] == b';' {
                let name = &s[i + 1..semi];
                match name {
                    b"amp" => out.push(b'&'),
                    b"lt" => out.push(b'<'),
                    b"gt" => out.push(b'>'),
                    b"quot" => out.push(b'"'),
                    b"apos" => out.push(b'\''),
                    b"nbsp" => out.extend_from_slice("\u{A0}".as_bytes()), // no line break there
                    _ if name.len() > 1 && name[0] == b'#' => {
                        // A character by number. What is no character -- NUL, a surrogate, past
                        // U+10FFFF, digits that overflow -- is U+FFFD, as HTML reads it.
                        let hex = name[1] == b'x' || name[1] == b'X';
                        let (mut cp, mut bad) = (0u32, false);
                        let first = if hex { 2 } else { 1 };
                        let mut k = first;
                        while k < name.len() {
                            let d = if hex { hex_digit(name[k]) } else { (name[k] as char).to_digit(10) };
                            let Some(d) = d else { break };
                            cp = cp * if hex { 16 } else { 10 } + d;
                            if cp > 0x10FFFF {
                                bad = true;
                                cp = 0x10FFFF;
                            }
                            k += 1;
                        }
                        if k == first || k != name.len() {
                            out.extend_from_slice(&s[i..=semi]); // not a number: left alone
                        } else {
                            append_utf8(&mut out, if bad || cp == 0 || (0xD800..=0xDFFF).contains(&cp) { 0xFFFD } else { cp });
                        }
                    }
                    _ => out.extend_from_slice(&s[i..=semi]), // not one we know: leave it alone
                }
                i = semi + 1;
                continue;
            }
            out.push(s[i]);
            i += 1;
            continue;
        }
        if s[i] != b'<' {
            out.push(s[i]);
            i += 1;
            continue;
        }

        // A tag. Everything up to the '>' -- markup DIL does not know is simply dropped. The
        // next '>' found last stands while the parse has not passed it.
        let tag = i + 1;
        if !gt_known || next_gt < tag {
            next_gt = tag;
            while next_gt < end && s[next_gt] != b'>' {
                next_gt += 1;
            }
            gt_known = true;
        }
        let gt = next_gt;
        if gt >= end {
            out.push(s[i]); // a '<' with no '>' after it is just a '<'
            i += 1;
            continue;
        }
        let closing = tag < gt && s[tag] == b'/';
        let name = if closing { tag + 1 } else { tag };
        // The tag's name is the word at the front of it; what follows is its attributes.
        let mut ne = name;
        while ne < gt && s[ne].is_ascii_alphanumeric() {
            ne += 1;
        }
        let tag_name = s[name..ne].to_ascii_lowercase();
        // <b/> and the like open nothing (they close at once). The '/' must stand alone: in
        // <a href=http://x/> it ends the address.
        let self_closing = !closing && gt > tag && s[gt - 1] == b'/' && (gt - 1 == ne || is_space(s[gt - 2]) || s[gt - 2] == b'"' || s[gt - 2] == b'\'');

        match tag_name.as_slice() {
            b"br" => {
                close_run!();
                out.push(b'\n');
                run_from = out.len();
            }
            _ if self_closing => {
                // An empty element of a kind that holds text: no text, no look.
            }
            b"b" | b"strong" => {
                close_run!();
                if closing {
                    close_tag(&mut stack, &mut open_count, &mut now, b'b');
                } else {
                    open_tag(&mut stack, &mut open_count, &now, b'b');
                    now.bold = 1;
                }
            }
            b"i" | b"em" => {
                close_run!();
                if closing {
                    close_tag(&mut stack, &mut open_count, &mut now, b'i');
                } else {
                    open_tag(&mut stack, &mut open_count, &now, b'i');
                    now.italic = 1;
                }
            }
            b"u" | b"s" | b"del" => {
                // StyledText: <u> underlines, <s> and <del> strike out.
                close_run!();
                let kind = if tag_name == b"u" { b'u' } else { b's' };
                if closing {
                    close_tag(&mut stack, &mut open_count, &mut now, kind);
                } else {
                    open_tag(&mut stack, &mut open_count, &now, kind);
                    if kind == b'u' {
                        now.underline = 1;
                    } else {
                        now.strike = 1;
                    }
                }
            }
            b"font" => {
                close_run!();
                if closing {
                    close_tag(&mut stack, &mut open_count, &mut now, b'f');
                } else {
                    open_tag(&mut stack, &mut open_count, &now, b'f');
                    // color="..." and size="...", in either order, quoted or not.
                    let mut a = ne;
                    while let Some((an, an_len, value)) = next_attribute(s, &mut a, gt) {
                        let is_color = is_name(s, an, an_len, "color");
                        if !is_color && !is_name(s, an, an_len, "size") {
                            continue;
                        }
                        if is_color {
                            if let Some(c) = parse_color(&value) {
                                now.color = c;
                                now.has_color = true;
                            }
                        } else if value.first().is_some_and(|&c| c == b'+' || c == b'-') {
                            // Deliberate departure from HTML (decided 2026-11-03): a relative size
                            // is fifths of the element's size, floored at 0.2x.
                            let step = atof(&value) as f32;
                            let f = 1.0f32 + 0.2f32 * step;
                            now.scale = if f > 0.2 { f } else { 0.2 };
                        } else {
                            // Absolute: pixels, not the HTML 1..7 scale.
                            now.px = atof(&value) as f32;
                        }
                    }
                }
            }
            b"a" => {
                close_run!();
                if closing {
                    close_tag(&mut stack, &mut open_count, &mut now, b'a');
                } else {
                    open_tag(&mut stack, &mut open_count, &now, b'a');
                    let mut a = ne;
                    let mut href = Vec::new();
                    while let Some((an, an_len, value)) = next_attribute(s, &mut a, gt) {
                        if is_name(s, an, an_len, "href") {
                            href = value;
                            break;
                        }
                    }
                    if keep_links {
                        // A run holds its link in 16 bits: past that many, the text shows
                        // without being one rather than as another's.
                        if links.len() < 32767 {
                            links.push(text(unescape(&href)));
                            now.link = links.len() as i16 - 1;
                        }
                    } else {
                        now.link = 0; // still a link to look at, with nowhere kept to go
                    }
                }
            }
            _ => {} // anything else: dropped, tag and all
        }
        i = gt + 1;
    }
    close_run!();
    Parsed { plain: text(out), runs, links }
}

/// Whether the text has anything in it that would be parsed as markup, which is what
/// Text.AutoText asks: a tag or an entity.
pub fn looks_like_markup(t: &str) -> bool {
    t.bytes().any(|c| c == b'<' || c == b'&')
}

// ---- Markdown ----

fn md_space(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

fn escaped(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for &c in s {
        match c {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// C's strchr on the punctuation a backslash takes literally (NUL matches, as strchr finds
/// the terminator).
fn is_punct(c: u8) -> bool {
    c == 0 || b"\\`*_{}[]()#+-.!<>|~\"'".contains(&c)
}

fn find_byte(s: &[u8], ch: u8, from: usize) -> Option<usize> {
    s.get(from..)?.iter().position(|&c| c == ch).map(|p| p + from)
}

fn find_seq(s: &[u8], m: &[u8], from: usize) -> Option<usize> {
    if from > s.len() {
        return None;
    }
    s[from..].windows(m.len()).position(|w| w == m).map(|p| p + from)
}

/// The next `ch` at or after `from`, remembered: every search for one character starts
/// further on than the last, so the answer found last holds until the search passes it.
#[derive(Default)]
struct Next {
    from: usize,
    at: Option<usize>,
    known: bool,
}

impl Next {
    fn of(&mut self, s: &[u8], ch: u8, from: usize) -> Option<usize> {
        if !self.known || from < self.from || self.at.is_some_and(|a| from > a) {
            self.at = find_byte(s, ch, from);
            self.known = true;
        }
        self.from = from;
        self.at
    }
}

/// The inline half: one block's text in, markup out.
fn inline_md(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut strong, mut em) = (false, false);
    let n = s.len();
    // A blank, for flanking: a space, a tab, or a hard break's mark.
    let blank = |ch: u8| md_space(ch) || ch == 1;
    let (mut next_rb, mut next_lb, mut next_rp, mut next_gt) = (Next::default(), Next::default(), Next::default(), Next::default());

    // The lengths of backtick runs nothing after a given place closes (CommonMark 6.1).
    let mut unclosed_from: Vec<Option<usize>> = Vec::new();
    let mut closing_run = |from: usize, ticks: usize| -> Option<usize> {
        if unclosed_from.get(ticks).copied().flatten().is_some_and(|u| from >= u) {
            return None;
        }
        let mut j = from;
        while j < n {
            if s[j] != b'`' {
                j += 1;
                continue;
            }
            let mut run = 0;
            while j + run < n && s[j + run] == b'`' {
                run += 1;
            }
            if run == ticks {
                return Some(j);
            }
            j += run;
        }
        if unclosed_from.len() <= ticks {
            unclosed_from.resize(ticks + 1, None);
        }
        unclosed_from[ticks] = Some(from);
        None
    };

    // A link's address, CommonMark's way: parentheses inside it in balanced pairs, a
    // backslash escaping the next character, ended by the ')' that closes the link or by the
    // blank before a title (review 2026-11-21c). The tables are made the first time a link is
    // tried.
    const NONE: u32 = u32::MAX;
    let mut tables: Option<(Vec<u32>, Vec<u32>, Vec<u32>)> = None;
    let mut address_end = |p: usize| -> Option<usize> {
        if n >= NONE as usize {
            return None;
        }
        let (next_special, next_blank, partner) = tables.get_or_insert_with(|| {
            let mut ns = vec![n as u32; n + 1];
            let mut nb = vec![n as u32; n + 1];
            for j in (0..n).rev() {
                let ch = s[j];
                ns[j] = if ch == b'(' || ch == b')' || ch == b'\\' || blank(ch) { j as u32 } else { ns[j + 1] };
                nb[j] = if blank(ch) { j as u32 } else { nb[j + 1] };
            }
            let mut partner = vec![NONE; n];
            let mut open = Vec::new();
            let mut j = 0;
            while j < n {
                if s[j] == b'\\' {
                    j += 1;
                } else if s[j] == b'(' {
                    open.push(j as u32);
                } else if s[j] == b')'
                    && let Some(o) = open.pop()
                {
                    partner[o as usize] = j as u32;
                }
                j += 1;
            }
            (ns, nb, partner)
        });
        let mut p = p;
        while p < n {
            p = next_special[p] as usize;
            if p >= n {
                return None;
            }
            match s[p] {
                b'\\' => p += 2,
                b'(' => {
                    let m = partner[p];
                    if m == NONE || next_blank[p] < m {
                        return None; // unbalanced, or a blank inside: not an address
                    }
                    p = m as usize + 1;
                }
                _ => return Some(p),
            }
        }
        None
    };

    // The next closing `mark` at or after `from`: one with no blank before it.
    let mut closers: [Next; 4] = Default::default(); // *, **, _, __
    let mut closer_after = |which: usize, mark: &[u8], from: usize| -> Option<usize> {
        let m = &mut closers[which];
        if !m.known || from < m.from || m.at.is_some_and(|a| from > a) {
            let mut q = find_seq(s, mark, from);
            while let Some(x) = q
                && blank(s[x - 1])
            {
                q = find_seq(s, mark, x + 1);
            }
            m.at = q;
            m.known = true;
        }
        m.from = from;
        m.at
    };

    let mut i = 0;
    while i < n {
        let c = s[i];
        // A backslash takes the punctuation after it literally.
        if c == b'\\' && i + 1 < n && is_punct(s[i + 1]) {
            out.extend(escaped(&s[i + 1..i + 2]));
            i += 2;
            continue;
        }
        // `code`: literal up to a run of as many backticks; a run nothing closes is literal,
        // the whole of it.
        if c == b'`' {
            let mut ticks = 0;
            while i + ticks < n && s[i + ticks] == b'`' {
                ticks += 1;
            }
            if let Some(end) = closing_run(i + ticks, ticks) {
                let mut code = &s[i + ticks..end];
                if code.len() >= 2 && code[0] == b' ' && code[code.len() - 1] == b' ' {
                    code = &code[1..code.len() - 1];
                }
                out.extend(escaped(code));
                i = end + ticks;
                continue;
            }
            out.extend(std::iter::repeat_n(b'`', ticks));
            i += ticks;
            continue;
        }
        // ![alt](url): the alt text. [text](url): a link. The `[` nearest the `]` opens it.
        let image = c == b'!' && i + 1 < n && s[i + 1] == b'[';
        if c == b'[' || image {
            let open = if image { i + 1 } else { i };
            let close = next_rb.of(s, b']', open + 1);
            let inner = if close.is_some() { next_lb.of(s, b'[', open + 1) } else { None };
            if let Some(close) = close
                && inner.is_none_or(|x| x > close)
                && close + 1 < n
                && s[close + 1] == b'('
                && next_rp.of(s, b')', close + 2).is_some()
            {
                let mut from = close + 2;
                while from < n && blank(s[from]) {
                    from += 1;
                }
                let end = address_end(from);
                // A title after the address ("...") is not shown: the link ends at the next ')'.
                let paren = match end {
                    None => None,
                    Some(e) if s[e] == b')' => Some(e),
                    Some(e) => next_rp.of(s, b')', e),
                };
                if let (Some(end), Some(paren)) = (end, paren) {
                    let label = &s[open + 1..close];
                    let mut url = Vec::new();
                    let mut k = from;
                    while k < end {
                        if s[k] == b'\\' && k + 1 < end && is_punct(s[k + 1]) {
                            k += 1;
                        }
                        url.push(s[k]);
                        k += 1;
                    }
                    if image {
                        out.extend(inline_md(label));
                    } else {
                        out.extend_from_slice(b"<a href=\"");
                        out.extend(escaped(&url));
                        out.extend_from_slice(b"\">");
                        out.extend(inline_md(label));
                        out.extend_from_slice(b"</a>");
                    }
                    i = paren + 1;
                    continue;
                }
            }
        }
        // <https://...>: an autolink.
        if c == b'<'
            && let Some(close) = next_gt.of(s, b'>', i + 1)
        {
            let inner = &s[i + 1..close];
            if find_seq(inner, b"://", 0).is_some() && !inner.contains(&b' ') {
                out.extend_from_slice(b"<a href=\"");
                out.extend(escaped(inner));
                out.extend_from_slice(b"\">");
                out.extend(escaped(inner));
                out.extend_from_slice(b"</a>");
                i = close + 1;
                continue;
            }
        }
        // ** / __ strong, * / _ emphasis. An underscore inside a word is just an underscore,
        // as CommonMark has it (snake_case stays itself).
        if c == b'*' || c == b'_' {
            let dbl = i + 1 < n && s[i + 1] == c;
            let mlen = if dbl { 2 } else { 1 };
            if c == b'_' {
                let before = i > 0 && s[i - 1].is_ascii_alphanumeric();
                let after = i + mlen < n && s[i + mlen].is_ascii_alphanumeric();
                if before && after {
                    out.extend(std::iter::repeat_n(b'_', mlen));
                    i += mlen;
                    continue;
                }
            }
            // CommonMark's flanking: a marker opens only with no blank after it, and with a
            // closer ahead; it closes only with no blank before it (review 2026-11-21c).
            let mark = [c; 2];
            let mark = &mark[..mlen];
            let open_now = if dbl { strong } else { em };
            let blank_before = i == 0 || blank(s[i - 1]);
            let blank_after = i + mlen >= n || blank(s[i + mlen]);
            let which = if c == b'_' { 2 } else { 0 } + if dbl { 1 } else { 0 };
            let acts = if open_now { !blank_before } else { !blank_after && closer_after(which, mark, i + mlen).is_some() };
            if acts {
                let (flag, tag): (&mut bool, &[u8]) = if dbl { (&mut strong, b"b") } else { (&mut em, b"i") };
                out.extend_from_slice(if *flag { b"</" } else { b"<" });
                out.extend_from_slice(tag);
                out.push(b'>');
                *flag = !*flag;
                i += mlen;
                continue;
            }
        }
        out.extend(escaped(&[c]));
        i += 1;
    }
    if em {
        out.extend_from_slice(b"</i>");
    }
    if strong {
        out.extend_from_slice(b"</b>");
    }
    out
}

/// Leading spaces, a tab counting as four: (columns, bytes).
fn indent_of(line: &[u8]) -> (usize, usize) {
    let (mut cols, mut at) = (0, 0);
    while at < line.len() && md_space(line[at]) {
        cols += if line[at] == b'\t' { 4 } else { 1 };
        at += 1;
    }
    (cols, at)
}

fn is_rule(t: &[u8]) -> bool {
    let (mut mark, mut count) = (0u8, 0);
    for &c in t {
        if md_space(c) {
            continue;
        }
        if c != b'-' && c != b'*' && c != b'_' {
            return false;
        }
        if mark != 0 && c != mark {
            return false;
        }
        mark = c;
        count += 1;
    }
    count >= 3
}

/// Markdown in, the markup subset out: Text.MarkdownText. Headings, paragraphs, lists,
/// quotes, fenced code, rules, emphasis, code spans, links and images' alt text.
pub fn markdown_to_markup(md: &str) -> String {
    let src = md.as_bytes();
    if src.is_empty() {
        return String::new();
    }
    let lines: Vec<&[u8]> = src
        .split(|&c| c == b'\n')
        .map(|l| l.strip_suffix(b"\r").unwrap_or(l))
        .collect();

    let mut out: Vec<u8> = Vec::new();
    let mut para: Vec<u8> = Vec::new(); // the paragraph being gathered, raw
    let mut blocks = false; // something was written already
    let (mut fenced, mut code_first) = (false, false);
    let (mut fence_ch, mut fence_len) = (0u8, 0usize);
    let separate = |out: &mut Vec<u8>, blocks: &mut bool, blank_line: bool| {
        if *blocks {
            out.extend_from_slice(if blank_line { b"\n\n" } else { b"\n" });
        }
        *blocks = true;
    };
    let flush_para = |out: &mut Vec<u8>, blocks: &mut bool, para: &mut Vec<u8>| {
        // A hard break on the paragraph's last line breaks nothing (CommonMark).
        while para.last().is_some_and(|&c| c == 1 || md_space(c)) {
            para.pop();
        }
        if para.is_empty() {
            return;
        }
        separate(out, blocks, true);
        out.extend(inline_md(para));
        para.clear();
    };

    let mut in_list = false;
    for raw in lines {
        let (indent, at) = indent_of(raw);
        let t = &raw[at..];
        // A fence's run of ` or ~ (review 2026-11-21c).
        let mut run = 0;
        if !t.is_empty() && (t[0] == b'`' || t[0] == b'~') {
            while run < t.len() && t[run] == t[0] {
                run += 1;
            }
        }
        if fenced {
            // Closed by a run of the same character, no shorter, and nothing after it.
            let mut rest = run;
            while rest < t.len() && md_space(t[rest]) {
                rest += 1;
            }
            if run > 0 && t[0] == fence_ch && run >= fence_len && rest == t.len() {
                fenced = false;
                continue;
            }
            if !code_first {
                out.push(b'\n');
            }
            out.extend(escaped(raw));
            code_first = false;
            continue;
        }
        // Opened by three or more; a backtick fence's info string has no backtick.
        if run >= 3 && (t[0] == b'~' || find_byte(t, b'`', run).is_none()) {
            flush_para(&mut out, &mut blocks, &mut para);
            separate(&mut out, &mut blocks, true);
            fenced = true;
            code_first = true;
            fence_ch = t[0];
            fence_len = run;
            in_list = false;
            continue;
        }
        if t.is_empty() {
            flush_para(&mut out, &mut blocks, &mut para);
            in_list = false;
            continue;
        }
        // A heading.
        if t[0] == b'#' {
            let mut level = 0;
            while level < t.len() && t[level] == b'#' {
                level += 1;
            }
            if level <= 6 && (level == t.len() || md_space(t[level])) {
                flush_para(&mut out, &mut blocks, &mut para);
                let mut title = t[level..].to_vec();
                // A closing run of '#' only after a blank (or as the whole title): "# C#" is
                // about C#, not C (review 2026-11-21c).
                while title.last().is_some_and(|&c| md_space(c)) {
                    title.pop();
                }
                let mut hashes = title.len();
                while hashes > 0 && title[hashes - 1] == b'#' {
                    hashes -= 1;
                }
                if hashes < title.len() && (hashes == 0 || md_space(title[hashes - 1])) {
                    title.truncate(hashes);
                }
                while title.last().is_some_and(|&c| md_space(c)) {
                    title.pop();
                }
                let lead = title.iter().take_while(|&&c| md_space(c)).count();
                let title = &title[lead..];
                separate(&mut out, &mut blocks, true);
                let size: Option<&[u8]> = match level {
                    1 => Some(b"+3"),
                    2 => Some(b"+2"),
                    3 => Some(b"+1"),
                    _ => None,
                };
                out.extend_from_slice(b"<b>");
                if let Some(sz) = size {
                    out.extend_from_slice(b"<font size=\"");
                    out.extend_from_slice(sz);
                    out.extend_from_slice(b"\">");
                }
                out.extend(inline_md(title));
                if size.is_some() {
                    out.extend_from_slice(b"</font>");
                }
                out.extend_from_slice(b"</b>");
                in_list = false;
                continue;
            }
        }
        if is_rule(t) && para.is_empty() {
            separate(&mut out, &mut blocks, true);
            out.extend_from_slice("────────────".as_bytes());
            in_list = false;
            continue;
        }
        // A block quote.
        if t[0] == b'>' {
            flush_para(&mut out, &mut blocks, &mut para);
            separate(&mut out, &mut blocks, false);
            let mut q = &t[1..];
            if q.first().is_some_and(|&c| md_space(c)) {
                q = &q[1..];
            }
            out.extend_from_slice(b"    <i>");
            out.extend(inline_md(q));
            out.extend_from_slice(b"</i>");
            in_list = false;
            continue;
        }
        // A list item: a bullet, or a number and a dot.
        let mut marker: Vec<u8> = Vec::new();
        let mut body_at = 0;
        if (t[0] == b'-' || t[0] == b'*' || t[0] == b'+') && t.len() > 1 && md_space(t[1]) {
            marker = "•".as_bytes().to_vec();
            body_at = 2;
        } else {
            let d = t.iter().take_while(|c| c.is_ascii_digit()).count();
            if d > 0 && d < t.len() && (t[d] == b'.' || t[d] == b')') && d + 1 < t.len() && md_space(t[d + 1]) {
                marker = t[..d].to_vec();
                marker.push(b'.');
                body_at = d + 2;
            }
        }
        if !marker.is_empty() {
            flush_para(&mut out, &mut blocks, &mut para);
            separate(&mut out, &mut blocks, !in_list);
            in_list = true;
            out.extend(std::iter::repeat_n(b' ', 2 + (indent / 2) * 2));
            out.extend(marker);
            out.push(b' ');
            out.extend(inline_md(&t[body_at..]));
            continue;
        }
        // A continuation of a list item: indented under it, or a lazy one straight after it
        // (CommonMark's lazy continuation line; review 2026-11-21c).
        if in_list && para.is_empty() {
            out.push(b' ');
            out.extend(inline_md(t));
            continue;
        }
        // Paragraph text. Two trailing spaces or a backslash break the line.
        let hard = raw.len() >= 2 && ((raw[raw.len() - 1] == b' ' && raw[raw.len() - 2] == b' ') || raw[raw.len() - 1] == b'\\');
        let mut piece = t;
        while let Some(&c) = piece.last()
            && (md_space(c) || (hard && c == b'\\'))
        {
            piece = &piece[..piece.len() - 1];
        }
        if para.last().is_some_and(|&c| c != b'\n') {
            para.push(b' ');
        }
        para.extend_from_slice(piece);
        in_list = false;
        if hard {
            para.push(1); // a line break, turned into <br> once the inline pass is done
        }
    }
    flush_para(&mut out, &mut blocks, &mut para);

    // The hard breaks marked above.
    let mut done = Vec::with_capacity(out.len());
    let mut i = 0;
    while i < out.len() {
        if out[i] == 1 {
            done.extend_from_slice(b"<br>");
            if out.get(i + 1) == Some(&b' ') {
                i += 1;
            }
            i += 1;
            continue;
        }
        done.push(out[i]);
        i += 1;
    }
    text(done)
}
