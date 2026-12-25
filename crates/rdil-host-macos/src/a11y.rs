//! VoiceOver for the main window (DIL's dil_a11y_cocoa.mm, its host side; ACCESSIBILITY):
//! after each frame, once a client has asked or VoiceOver runs, rdil-ui's accessibility tree
//! is rebuilt and published to rdil_sys::macos::ax with what changed; the presses VoiceOver
//! asked for come back as taps, its increments as the slider's own keys.

use rdil_sys::macos::ax::{self, AxChange, AxNode, AxValue};
use rdil_ui::a11y::{A11yTree, Role};
use rdil_ui::{Ctx, Cx, ItemId};
use std::collections::HashMap;

/// The role VoiceOver is told (DIL's mac_role).
pub fn mac_role(r: Role) -> &'static str {
    match r {
        Role::Button => "AXButton",
        Role::CheckBox | Role::Switch => "AXCheckBox",
        // (a tab is a radio button there)
        Role::RadioButton | Role::PageTab => "AXRadioButton",
        Role::MenuItem => "AXMenuItem",
        Role::List => "AXList",
        Role::StaticText | Role::AlertMessage => "AXStaticText",
        Role::EditableText => "AXTextField",
        Role::Image => "AXImage",
        Role::Slider => "AXSlider",
        Role::ProgressBar => "AXProgressIndicator",
        Role::ComboBox => "AXPopUpButton",
        Role::Link => "AXLink",
        Role::Header => "AXHeading",
        Role::ListItem => "AXCell",
        Role::None | Role::Dialog => "AXGroup",
    }
}

fn item_key(it: ItemId) -> u64 {
    let mut s = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&it, &mut s);
    std::hash::Hasher::finish(&s)
}

/// The main window's tree as VoiceOver last had it.
#[derive(Default)]
pub struct Ax {
    tree: A11yTree,
    published: Vec<AxNode>,
    items: HashMap<u64, ItemId>,
}

impl Ax {
    /// After a frame of the main window whose content is `root`. Answers the taps a client
    /// asked for (view px), to be pressed in the next frame.
    pub fn frame(&mut self, cx: &mut Cx, screen: &mut dyn rdil_ui::registry::AnyComponent, c: &Ctx, root: ItemId) -> Vec<(f32, f32)> {
        let asked = ax::wanted();
        if asked != cx.tree.names_wanted() {
            cx.tree.set_names_wanted(asked);
            if asked {
                cx.tree.want_next_frame();
            }
        }
        if !asked {
            return Vec::new();
        }
        let layers = rdil_ui::popup::overlay::a11y_layers(cx, root);
        // VoiceOver's increments and decrements: the slider's own keys
        for (key, dir) in ax::take_steps() {
            if let Some(&item) = self.items.get(&key) {
                screen.dispatch_with(cx, c, &mut |cx, d| {
                    rdil_ui::a11y::adjust_item(cx, d, c, root, &layers, item, dir);
                });
                cx.tree.want_next_frame();
            }
        }
        let (_, change) = self.tree.rebuild(&mut cx.tree, root, &layers);
        let nodes = &self.tree.nodes;
        let mut focus = nodes.iter().rposition(|n| n.focused).map_or(-1, |i| i as i32);
        // a pane that opened takes VoiceOver's focus unless the keyboard's is in it; one
        // that closed hands it back to its opener
        if let Some(cf) = change.focus
            && (change.closed || focus < 0 || nodes[focus as usize].layer != nodes[cf].layer)
        {
            focus = cf as i32;
        }
        let fresh: Vec<AxNode> = nodes
            .iter()
            .map(|n| AxNode {
                role: mac_role(n.role),
                switch: n.role == Role::Switch,
                label: n.name.clone(),
                help: n.description.clone(),
                value: if n.checkable {
                    AxValue::Checked(n.checked)
                } else if n.role == Role::StaticText {
                    AxValue::Text(n.name.clone())
                } else if n.adjustable {
                    AxValue::Text(n.description.clone())
                } else {
                    AxValue::None
                },
                enabled: n.enabled,
                focused: n.focused,
                frame: (n.bounds.x, n.bounds.y, n.bounds.w, n.bounds.h),
                parent: n.parent.map_or(-1, |p| p as i32),
                children: n.children.iter().map(|&c| c as i32).collect(),
                pressable: n.clickable || n.checkable,
                adjustable: n.adjustable,
                key: item_key(n.item),
            })
            .collect();
        // what VoiceOver is to be told
        let old = &self.published;
        let mut ch = AxChange { structure: old.len() != fresh.len(), announce: change.announce.clone(), ..AxChange::default() };
        if !ch.structure {
            for (i, (a, b)) in fresh.iter().zip(old).enumerate() {
                if a.parent != b.parent || a.role != b.role || a.children != b.children {
                    ch.structure = true;
                    break;
                }
                if a.value != b.value {
                    ch.values.push(i);
                } else if a.label != b.label {
                    ch.titles.push(i);
                }
            }
        }
        if fresh != self.published || !ch.announce.is_empty() || focus >= 0 {
            self.items = nodes.iter().map(|n| (item_key(n.item), n.item)).collect();
            ax::publish(fresh.clone(), focus, &ch);
            self.published = fresh;
        }
        ax::take_taps()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn roles() {
        use rdil_ui::a11y::Role;
        assert_eq!(super::mac_role(Role::Button), "AXButton");
        assert_eq!(super::mac_role(Role::Switch), "AXCheckBox");
        assert_eq!(super::mac_role(Role::None), "AXGroup");
    }
}
