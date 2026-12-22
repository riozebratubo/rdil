//! Where the user's types are found (D53): `mod dil_types` in every generated file names
//! each component, struct, enum and global as the .dil does, which is what native code
//! writes (`dil_types::Box`).
//!
//! A type named like something the generated Rust writes unqualified would hide it. Such a
//! one -- and only such a one -- is renamed as the source is read (lexer::set_renamed), so
//! the generated code holds it as `Box_dilT`; dil_types and every string it prints keep
//! the name as written. A file with no such name generates as before.

use super::Emitter;
use crate::ast::File;
use crate::lexer::RENAMED_SUFFIX;
use std::fmt::Write as _;

/// What the generated code names without a path: std's prelude and traits it derives or
/// uses, and what `use rdil_ui::generated::*` brings in.
const RESERVED: &[&str] = &[
    "Box", "Option", "Some", "None", "Result", "Ok", "Err", "Vec", "String", "ToString", "ToOwned", "Default", "Clone", "Copy", "Debug", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Iterator", "IntoIterator",
    "Extend", "From", "Into", "AsRef", "AsMut", "Send", "Sync", "Sized", "Unpin", "Drop", "Fn", "FnMut", "FnOnce", "Any", "Cell", "RefCell", "HashMap", "BTreeMap", "NativeRef", "Rc",
    // rdil_ui::generated
    "Cx", "VectorIcon", "VectorOp", "VectorPath", "IconCap", "IconJoin", "FillMode", "TileMode", "Bounds", "Direction", "Flickable", "PullLook", "Movement", "PathEntry", "PathMark", "GroupsHow", "TreeModel", "TreeModelId",
    "TableModelId", "Select", "SelectionBehavior", "SelectionMode", "TableCall", "TableKind", "GridFlow", "Place", "Position", "Range", "Snap", "ViewCall", "ViewProps", "BarPolicy", "ScrollBar", "DragAttached", "DropArea",
    "Easing", "EasingCurve", "Anim", "AnimColor", "AnimReal", "AnimSize", "AnimSpec", "AnimTree", "AnimTreeColor", "AnimTreeReal", "AnimTreeSize", "Behavior", "TreeStep", "Reversing", "Smoothed", "Spring", "AnimId", "AnimProp",
    "AnimWhat", "Animation", "PropHow", "PropertyAnimation", "RotationDirection", "MultiPointTouchArea", "TouchPoint", "Timer", "Combo", "KeyEvent", "KeyNavigation", "KeysAttached", "Shortcut", "Step", "Args", "DragHandler",
    "Fire", "Handler", "HandlerId", "HoverHandler", "MouseArea", "PinchHandler", "TapHandler", "TapPolicy", "WheelHandler", "AnchorLine", "AnchorRef", "AnchorTarget", "Anchors", "ItemId", "Kind", "LayoutAttached", "LayoutEnv",
    "Tree", "Axis", "BoxLayout", "Flow", "Grid", "GridLayout", "Positioner", "StackLayout", "Capitalization", "Markup", "Text", "TextStyle", "EchoMode", "TextInput", "WrapMode", "DoubleValidator", "IntValidator", "Notation",
    "Validator", "RichRun", "Regex", "RegexMatch", "CalendarDay", "Date", "WeekdayName", "Align", "Color", "Constraints", "Ctx", "Rect", "Size", "SizeMode", "Container", "Image", "Bits", "CallbackInfo", "CompRef", "ElementInfo",
    "Listeners", "PropInfo", "Reflect", "Reflected", "SignalSink", "TypeInfo", "Value", "ValueType", "EntityHost", "Handle", "DrawList", "Elide", "Wrap",
    // and by name elsewhere in what is generated
    "DirtyBits", "Wake", "ModelId", "ModelQueue", "NoUp", "LayoutFlag", "Path", "Signal",
];

/// The names of this file's and its imports' types that have to be renamed.
pub fn hiding_names(f: &File) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let all = f.components.iter().map(|c| &c.name).chain(f.structs.iter().filter(|s| !s.builtin && !s.native).map(|s| &s.name)).chain(f.enums.iter().filter(|e| !e.builtin).map(|e| &e.name)).chain(f.globals.iter().map(|g| &g.name));
    for n in all {
        if RESERVED.contains(&n.as_str()) && !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

/// A renamed name put back in what the program shows: inside string literals only.
pub(super) fn restore_strings(code: &str) -> String {
    if !code.contains(RENAMED_SUFFIX) {
        return code.to_string();
    }
    let mut out = String::with_capacity(code.len());
    for line in code.split_inclusive('\n') {
        let mut inside = false;
        let mut chars = line.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if inside && line[i..].starts_with(RENAMED_SUFFIX) {
                for _ in 1..RENAMED_SUFFIX.len() {
                    chars.next();
                }
                continue;
            }
            out.push(c);
            match c {
                '\\' if inside => {
                    if let Some((_, next)) = chars.next() {
                        out.push(next);
                    }
                }
                // (a char literal holding a quote is not the start of a string)
                '"' if inside || !line[..i].ends_with('\'') => inside = !inside,
                '/' if !inside && line[i + 1..].starts_with('/') => {
                    out.extend(chars.by_ref().map(|x| x.1));
                }
                _ => {}
            }
        }
    }
    out
}

impl Emitter<'_> {
    pub(super) fn dil_types(&self, o: &mut String) {
        let f = self.f;
        let mut names: Vec<&str> = Vec::new();
        // (an imported file's are re-exported from its own dil_types, below)
        names.extend(f.components.iter().filter(|c| !c.imported).map(|c| c.name.as_str()));
        names.extend(f.structs.iter().filter(|s| !s.imported && !s.builtin && !s.native).map(|s| if s.cxx.is_empty() { s.name.as_str() } else { s.cxx.as_str() }));
        names.extend(f.enums.iter().filter(|e| !e.imported && !e.builtin && !e.items.is_empty()).map(|e| e.name.as_str()));
        names.extend(f.globals.iter().filter(|g| !g.imported && !g.routes).map(|g| g.name.as_str()));
        let mut seen: Vec<&str> = Vec::new();
        let _ = writeln!(o, "\n/// The .dil's own types, by the names it gives them: what native code writes.\npub mod dil_types {{");
        for n in names {
            if seen.contains(&n) || n.is_empty() || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            seen.push(n);
            let alias = match n.strip_suffix(RENAMED_SUFFIX) {
                Some(written) => format!("{n} as {written}"),
                None => n.to_string(),
            };
            let _ = writeln!(o, "    #[allow(unused_imports)]\n    pub use super::{alias};");
        }
        for module in self.import_modules() {
            let _ = writeln!(o, "    #[allow(unused_imports)]\n    pub use super::super::{module}::dil_types::*;");
        }
        let _ = writeln!(o, "}}");
    }
}
