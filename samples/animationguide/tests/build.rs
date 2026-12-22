//! The guide's four cards, compiled as DIL's `dil_add_test(animation_test DIL ...)` does
//! (no reflection: these tests read properties and tap by position).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["../fade_card.dil", "../spring_card.dil", "../swipe_card.dil", "../page_flow.dil"], &rdilc::build::Options::default());
}
