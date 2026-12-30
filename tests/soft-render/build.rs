// The samples' pages compiled into OUT_DIR, with every control they reach.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["../../samples/controlsgallery/gallery.dil", "../../samples/effects/effects.dil", "../../samples/gfx/gfx.dil"], &rdilc::build::Options::default());
}
