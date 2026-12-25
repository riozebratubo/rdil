#!/usr/bin/env python3
"""One-off: carries dilc's "a repeated slot's block may start at a property" (2026-12-24) to
rdilc. Run once from the repo root; kept for the record of what was changed where."""
import io
import os

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))


def patch(rel, pairs):
    path = os.path.join(ROOT, rel.replace("/", os.sep))
    raw = io.open(path, encoding="utf-8", newline="").read()
    crlf = "\r\n" in raw
    text = raw.replace("\r\n", "\n")
    for old, new in pairs:
        if text.count(old) != 1:
            raise SystemExit("%s: %d matches of:\n%s" % (rel, text.count(old), old))
        text = text.replace(old, new)
    io.open(path, "w", encoding="utf-8", newline="").write(text.replace("\n", "\r\n") if crlf else text)


patch("rdilc/src/ast.rs", [(
    """    pub repeat_block: Option<ElemId>,
    pub count_prop: String,
""",
    """    pub repeat_block: Option<ElemId>,
    pub count_prop: String,
    /// The property the block's range starts at (`for i in control.first..control.last`,
    /// a window of a long list); "" for a block that counts from 0.
    pub from_prop: String,
""")])

patch("rdilc/src/sema/slots.rs", [
    ("""                let mut from = Expr::new(ExprKind::Number, cloc);
                from.is_int = true;
""", """                let mut from = Expr::new(ExprKind::Number, cloc);
                from.is_int = true;
                if !s.from_prop.is_empty() {
                    // The block holding the slot starts at a property of the component:
                    // these start there too (`inst.<from_prop>`).
                    let mut first = Expr::new(ExprKind::Ident, cloc);
                    first.text = iid.clone();
                    from = Expr::new(ExprKind::Member, cloc);
                    from.text = s.from_prop.clone();
                    from.a.push(first);
                }
"""),
    ("""                let b = f.elem(blk);
                let mut prop = String::new();
                if let (Some(to), Some(from)) = (b.repeat_to.as_deref(), b.repeat_from.as_deref())
                    && b.repeat_model.is_none()
                    && !b.detached
                    && !b.in_view
                    && b.owning_repeat.is_none()
                    && from.kind == ExprKind::Number
                    && from.num == 0.0
                {
                    if to.kind == ExprKind::Ident {
                        prop = to.text.clone();
                    } else if to.kind == ExprKind::Member && !to.a.is_empty() && to.a[0].kind == ExprKind::Ident && croot.is_some_and(|r| f.elem(r).has_id(&to.a[0].text)) {
                        prop = to.text.clone();
                    }
                }
                let known = !prop.is_empty() && f.components[ci].props.iter().any(|p| p.name == prop);
                if !known {
""", """                // ...or from another property of the component to that one (`for i in
                // control.first..control.last`): a window of a long list. The instance's
                // elements run over the same range, and the two are paired by their place
                // in it (emit's feed_code), so the window moves without anything made again.
                let b = f.elem(blk);
                let mut prop = String::new();
                let mut from_prop = String::new();
                // A property of the component, written bare or through its root's id.
                let own_prop = |x: &Expr| -> String {
                    let name = if x.kind == ExprKind::Ident {
                        x.text.clone()
                    } else if x.kind == ExprKind::Member && !x.a.is_empty() && x.a[0].kind == ExprKind::Ident && croot.is_some_and(|r| f.elem(r).has_id(&x.a[0].text)) {
                        x.text.clone()
                    } else {
                        String::new()
                    };
                    if !name.is_empty() && f.components[ci].props.iter().any(|p| p.name == name) { name } else { String::new() }
                };
                if let (Some(to), Some(from)) = (b.repeat_to.as_deref(), b.repeat_from.as_deref())
                    && b.repeat_model.is_none()
                    && !b.detached
                    && !b.in_view
                    && b.owning_repeat.is_none()
                {
                    let from_zero = from.kind == ExprKind::Number && from.num == 0.0;
                    if !from_zero {
                        from_prop = own_prop(from);
                    }
                    if from_zero || !from_prop.is_empty() {
                        prop = own_prop(to);
                    }
                }
                if prop.is_empty() {
"""),
    ("""a slot there needs the block to count from 0 to one of the component's own""",
     """a slot there needs the block to count from 0, or from one of the component's own properties, to one of the component's own"""),
    ("""                s.repeat_block = Some(blk);
                s.count_prop = prop;
""", """                s.repeat_block = Some(blk);
                s.count_prop = prop;
                s.from_prop = from_prop;
"""),
])

patch("rdilc/src/emit/blocks_more.rs", [
    ("""                let (dil_i, dil_it) = ({vp}[k{n}].i, {item});\\n""",
     """                let (dil_i, dil_it) = (k{n} as i32, {item});\\n"""),
    ("""        let gone = format!("            if let Some(dil_i) = {vp}.last().map(|r| r.i) {{\\n""",
     """        // (A slot's elements and its holders are paired by their place in the range, not by
        // the index: a range that starts part way down a long list -- a window of it --
        // moves on with both left as they are.)
        let gone = format!("            if let Some(dil_i) = {vp}.len().checked_sub(1).map(|k| k as i32) {{\\n"""),
])

patch("rdilc/src/emit/mod.rs", [
    ("""if let Some(Some(dil_it)) = usize::try_from(at).ok().and_then(|i| self.dil_slot_{cxx}_items.get(i)).copied() {{""",
     """if let Some(Some(dil_it)) = usize::try_from(at.wrapping_sub(from)).ok().and_then(|i| self.dil_slot_{cxx}_items.get(i)).copied() {{"""),
])
print("ok")
