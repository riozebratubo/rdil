//! Vector icons (dil_emit.cpp's compiled SVGs): each literal `.svg` source as static data,
//! registered with the context by what is made from this file (D39), so an Image whose
//! source is worked out while running finds them by name too.
//!
//! Not yet: icons no Image names literally (dil_app's ICONS directory).

use super::Emitter;
use crate::ast::Element;
use std::fmt::Write as _;

impl<'a> Emitter<'a> {
    /// The elements with a compiled SVG, each file once, in the order they are met.
    fn icon_elements(&self) -> Vec<&'a Element> {
        let mut out: Vec<&'a Element> = Vec::new();
        let f = self.f;
        for info in self.infos {
            if info.comp.is_none_or(|c| f.components[c.idx()].imported) {
                continue;
            }
            for e in info.elements.iter().map(|&el| f.elem(el)) {
                if e.image_svg.is_some() && !out.iter().any(|o| o.image_path == e.image_path) {
                    out.push(e);
                }
            }
        }
        out
    }

    fn icon_name(&self, e: &Element) -> String {
        let i = self.icon_elements().iter().position(|o| o.image_path == e.image_path).unwrap_or(0);
        format!("DIL_ICON{i}")
    }

    /// The statics.
    pub(super) fn icon_statics(&self, o: &mut String) {
        for (i, e) in self.icon_elements().into_iter().enumerate() {
            let Some(icon) = &e.image_svg else { continue };
            crate::icons_mode::write_static(o, &format!("DIL_ICON{i}"), &e.image_path, icon);
        }
    }

    /// In a constructor.
    pub(super) fn icon_register(&self) -> String {
        let n = self.icon_elements().len();
        if n == 0 {
            return String::new();
        }
        let all: Vec<String> = (0..n).map(|i| format!("&DIL_ICON{i}")).collect();
        format!("        icons::register(cx, &[{}]);\n", all.join(", "))
    }

    /// An Image's literal source that is an icon.
    pub(super) fn icon_source(&self, o: &mut String, e: &Element, item: &str) {
        let _ = writeln!(o, "        cx.tree.set_image_vector({item}, &{}, {});", self.icon_name(e), super::rust_str(&e.image_path));
    }
}
