//! States and animation (dil_sema.cpp 20151..): so far run()'s state enums, with
//! state_name_ok and group_label_of; the state machines join as they are ported.

use crate::ast::{ElemId, EnumDecl, EnumItem, ExprKind, File};
use crate::cxx_names::is_keyword;
use crate::diag::Loc;
use std::collections::BTreeSet;

/// Whether a state's name can be an enumerator: an identifier, not C++'s.
pub fn state_name_ok(n: &str) -> bool {
    let b = n.as_bytes();
    if b.is_empty() || !(b[0].is_ascii_alphabetic() || b[0] == b'_') {
        return false;
    }
    b.iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_') && !is_keyword(n) && !crate::cxx_names::is_c_macro(n) && !crate::cxx_names::is_std_typedef(n)
}

/// A StateGroup's name among the component's members: its id, or `group<n>` for the n-th
/// one without an id.
pub fn group_label_of(id: &str, unnamed: i32) -> String {
    if id.is_empty() { format!("group{unnamed}") } else { id.to_string() }
}

/// run()'s state enums, for the root and each StateGroup under it.
pub fn state_enums_walk(f: &mut File, ci: usize, root: ElemId, e: ElemId, groups: &mut i32) {
    let is_root = e == root;
    let group = f.elem(e).kind == "StateGroup";
    if is_root || group {
        let el = f.elem(e);
        let mut names: Vec<(String, Loc)> = el.states.iter().map(|st| (st.name.clone(), st.loc)).collect();
        for &ch in &el.children {
            let c = f.elem(ch);
            if c.kind == "State" && c.attached_as == "states" {
                for a in &c.props {
                    if a.name == "name"
                        && let Some(v) = &a.value
                        && v.kind == ExprKind::StringLit
                    {
                        names.push((v.text.clone(), a.loc));
                    }
                }
            }
        }
        if group || el.has_states || !names.is_empty() {
            let c = &f.components[ci];
            let label = group_label_of(&el.id, *groups);
            let name = if is_root { format!("{}State", c.name) } else { format!("{}_{label}State", c.name) };
            let mut en = EnumDecl { loc: el.loc, name: name.clone(), imported: c.imported, states: true, ..EnumDecl::default() };
            en.items.push(EnumItem { loc: el.loc, name: "base".into(), ..EnumItem::default() });
            let mut seen = BTreeSet::from(["base".to_string()]);
            for (n, loc) in names {
                if !state_name_ok(&n) || !seen.insert(n.clone()) {
                    continue;
                }
                en.items.push(EnumItem { loc, name: n, ..EnumItem::default() });
            }
            f.elem_mut(e).state_enum = name.clone();
            if is_root {
                f.components[ci].state_enum = name;
            }
            f.enums.push(en);
        }
        if group && f.elem(e).id.is_empty() {
            *groups += 1;
        }
    }
    for ch in f.elem(e).children.clone() {
        state_enums_walk(f, ci, root, ch, groups);
    }
}
