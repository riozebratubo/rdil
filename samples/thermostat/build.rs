// thermostat.dil compiled into OUT_DIR, with every control it reaches; its faces cut to the
// characters it writes; and, when THERMOSTAT_GLYPHS names a file the PC's program wrote
// with --bake-glyphs, those glyphs carried in the program.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["thermostat.dil"], &rdilc::build::Options::default());

    // every character the app shows is written in thermostat.dil: a face is 96 KB whole
    // and 45 KB cut to those
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../from-dil/dil/fonts/roboto-flex");
    let sources = [Path::new(env!("CARGO_MANIFEST_DIR")).join("thermostat.dil")];
    for face in ["RobotoFlex-Regular.ttf", "RobotoFlex-Medium.ttf", "RobotoFlex-Bold.ttf"] {
        println!("cargo:rerun-if-changed={}", fonts.join(face).display());
        if let Err(why) = rdilc::font_subset::cut_to_file(&fonts.join(face), &out.join(face), &sources, false) {
            panic!("{face} could not be cut: {why}");
        }
    }

    println!("cargo:rustc-check-cfg=cfg(thermostat_glyphs)");
    println!("cargo:rerun-if-env-changed=THERMOSTAT_GLYPHS");
    if let Some(file) = std::env::var_os("THERMOSTAT_GLYPHS").filter(|f| Path::new(f).is_file()) {
        println!("cargo:rerun-if-changed={}", Path::new(&file).display());
        println!("cargo:rustc-env=THERMOSTAT_GLYPHS={}", Path::new(&file).display());
        println!("cargo:rustc-cfg=thermostat_glyphs");
    }
}
