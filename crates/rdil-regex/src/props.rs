//! \p{...} and \P{...}: the Unicode property sets a regular expression names (DIL's
//! dil_regex_props.cpp). Names are JavaScript's, exact: `\p{Script=Greek}`,
//! `\p{sc=Grek}`, `\p{L}`, `\p{Emoji}`.

use crate::program::Range;
use rdil_text::tables::regex_props::{BIN_NAMES, DATA, GC_NAMES, GC_SET, SC_NAMES, SETS};

fn decode(set: usize, out: &mut Vec<Range>) {
    let (offset, count) = SETS[set];
    let mut p = offset as usize;
    let mut varint = || {
        let mut v = 0u32;
        let mut shift = 0;
        loop {
            let b = DATA[p];
            p += 1;
            v |= ((b & 0x7F) as u32) << shift;
            if b & 0x80 == 0 {
                return v;
            }
            shift += 7;
        }
    };
    let mut prev: i64 = -1;
    for _ in 0..count {
        let lo = (prev + 1 + varint() as i64) as u32;
        let hi = lo + varint();
        out.push(Range { lo, hi });
        prev = hi as i64;
    }
}

fn gc(mask: u32, out: &mut Vec<Range>) {
    for (i, &set) in GC_SET.iter().enumerate() {
        if mask & (1 << i) != 0 {
            decode(set as usize, out);
        }
    }
}

pub(crate) fn lookup(name: &str, value: &str) -> Result<Vec<Range>, String> {
    let mut out = vec![];
    if value.is_empty() {
        // a lone name: a General_Category value, or a binary property
        if let Ok(i) = GC_NAMES.binary_search_by(|e| e.0.cmp(name)) {
            gc(GC_NAMES[i].1, &mut out);
            return Ok(out);
        }
        if let Ok(i) = BIN_NAMES.binary_search_by(|e| e.0.cmp(name)) {
            decode(BIN_NAMES[i].1 as usize, &mut out);
            return Ok(out);
        }
        return Err(format!(
            "\\p{{{name}}}: '{name}' is neither a General_Category value nor a binary property (names are exact: \
             \\p{{Lu}}, \\p{{Letter}}, \\p{{Emoji}})"
        ));
    }
    if name == "General_Category" || name == "gc" {
        if let Ok(i) = GC_NAMES.binary_search_by(|e| e.0.cmp(value)) {
            gc(GC_NAMES[i].1, &mut out);
            return Ok(out);
        }
        return Err(format!("\\p{{{name}={value}}}: '{value}' is not a General_Category value"));
    }
    if matches!(name, "Script" | "sc" | "Script_Extensions" | "scx") {
        let ext = matches!(name, "Script_Extensions" | "scx");
        if let Ok(i) = SC_NAMES.binary_search_by(|e| e.0.cmp(value)) {
            let set = if ext { SC_NAMES[i].2 } else { SC_NAMES[i].1 };
            if set != 0xFFFF {
                decode(set as usize, &mut out);
            }
            return Ok(out); // a script no code point has (yet): the empty set
        }
        return Err(format!("\\p{{{name}={value}}}: '{value}' is not a script"));
    }
    Err(format!(
        "\\p{{{name}={value}}}: a property with a value is General_Category (gc), Script (sc) or Script_Extensions (scx)"
    ))
}
