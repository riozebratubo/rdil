//! blocks_global.dil.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["blocks_global.dil", "shape_for.dil", "global_dialog.dil", "shown_later.dil", "page_dialogs.dil", "sheet_shown.dil", "pathview-1112-probe.dil", "stretch-factor-probe.dil", "pathview_drag.dil"],&rdilc::build::Options { hooks: true, ..Default::default() });
}
