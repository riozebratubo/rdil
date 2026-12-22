//! Compiles dav1d as DIL does (dil/cmake/dil_image_formats.cmake, `IMAGE_AVIF`): C only,
//! the bit-depth templates twice -- for 8 and for 10/12 bits, as dav1d's own meson build
//! compiles them -- and always optimised (unoptimised dav1d takes seconds over a photo).
//! Then the shim (shim.c), the only C rdil carries of its own (D20).

use std::fs;
use std::path::PathBuf;

const COMMON: &[&str] = &[
    "cdf.c", "cpu.c", "ctx.c", "data.c", "decode.c", "dequant_tables.c", "getbits.c", "intra_edge.c", "itx_1d.c", "lf_mask.c", "lib.c", "log.c", "mem.c", "msac.c", "obu.c", "pal.c", "picture.c", "qm.c", "ref.c", "refmvs.c", "scan.c", "tables.c",
    "thread_task.c", "warpmv.c", "wedge.c",
];
const TMPL: &[&str] = &[
    "cdef_apply_tmpl.c",
    "cdef_tmpl.c",
    "fg_apply_tmpl.c",
    "filmgrain_tmpl.c",
    "ipred_prepare_tmpl.c",
    "ipred_tmpl.c",
    "itx_tmpl.c",
    "lf_apply_tmpl.c",
    "loopfilter_tmpl.c",
    "looprestoration_tmpl.c",
    "lr_apply_tmpl.c",
    "mc_tmpl.c",
    "recon_tmpl.c",
];

fn main() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets it"));
    let dir = here.join("..").join("..").join("third_party").join("dav1d");
    let src = dir.join("src");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let apple = matches!(std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref(), Ok("apple"));

    let mut b = cc::Build::new();
    b.include(dir.join("config")).include(&dir).include(dir.join("include")).include(&src);
    let msvc = b.get_compiler().is_like_msvc();
    b.opt_level(2).warnings(false).cargo_warnings(false);
    if msvc {
        b.include(dir.join("include").join("compat").join("msvc"));
        for f in ["/W0", "/wd4028", "/wd4090", "/wd4996"] {
            b.flag(f);
        }
    } else {
        for f in ["-w", "-fvisibility=hidden", "-fno-math-errno", "-std=gnu11"] {
            b.flag(f);
        }
    }
    if !windows && !apple {
        b.define("_GNU_SOURCE", None);
    }
    for f in COMMON {
        println!("cargo:rerun-if-changed={}", src.join(f).display());
        b.file(src.join(f));
    }
    if windows {
        b.file(src.join("win32").join("thread.c"));
    }
    // each template once per bit depth: a file of its own that says which and includes it
    for bits in [8, 16] {
        for f in TMPL {
            let path = src.join(f);
            println!("cargo:rerun-if-changed={}", path.display());
            let unit = out.join(format!("bd{bits}_{f}"));
            fs::write(&unit, format!("#define BITDEPTH {bits}\n#include \"{}\"\n", path.display().to_string().replace('\\', "/"))).expect("OUT_DIR");
            b.file(unit);
        }
    }
    let shim = here.join("shim.c");
    println!("cargo:rerun-if-changed={}", shim.display());
    b.file(shim);
    no_unwind_tables(&mut b);
    b.compile("rdil_dav1d");
}

/// DIL's release flags for C (dil/CMakeLists.txt): no unwind tables on Android and Linux, where
/// nothing walks a C frame (a panic aborts, and a native crash report reads the stack without
/// them). Measured on an app's Android library: -93 KB, SQLite's .eh_frame and its
/// outlined pieces. Debug builds keep them. DECISIONS D90.
fn no_unwind_tables(b: &mut cc::Build) {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if (os == "android" || os == "linux") && std::env::var("PROFILE").as_deref() == Ok("release") {
        b.flag("-fno-unwind-tables").flag("-fno-asynchronous-unwind-tables");
    }
}
