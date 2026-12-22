//! The controls library as rdilc compiles it, a module a style: `material::button::Button`
//! and the rest, with `material::dil_init_modules(cx)` to call once for each context
//! (DECISIONS D60). The suites beside this file drive them.

#[cfg(feature = "simple")]
pub mod simple {
    include!(concat!(env!("OUT_DIR"), "/simple/dil_app.rs"));
}

#[cfg(feature = "material")]
pub mod material {
    include!(concat!(env!("OUT_DIR"), "/material/dil_app.rs"));
}

#[cfg(feature = "cupertino")]
pub mod cupertino {
    include!(concat!(env!("OUT_DIR"), "/cupertino/dil_app.rs"));
}

#[cfg(feature = "fluent")]
pub mod fluent {
    include!(concat!(env!("OUT_DIR"), "/fluent/dil_app.rs"));
}

#[cfg(feature = "materialyou")]
pub mod materialyou {
    include!(concat!(env!("OUT_DIR"), "/materialyou/dil_app.rs"));
}

#[cfg(feature = "material2")]
pub mod material2 {
    include!(concat!(env!("OUT_DIR"), "/material2/dil_app.rs"));
}

#[cfg(feature = "materialp")]
pub mod materialp {
    include!(concat!(env!("OUT_DIR"), "/materialp/dil_app.rs"));
}

/// An app's icons, findable by name once `icons::register(cx)` has run (build.rs
/// compiles them: DIL's icon-dtest.ps1 `dilc --compile-icons`).
pub mod icons {
    include!(concat!(env!("OUT_DIR"), "/dil_icons.rs"));
}

/// The style a suite drives (DIL's `screen-test.ps1 -Style`): material when it is built,
/// else the first of the others that is -- `cargo test -p rdil-test-controls
/// --no-default-features --features simple` runs the suites in simple.
#[cfg(feature = "material")]
pub use material as style;
#[cfg(all(not(feature = "material"), feature = "simple"))]
pub use simple as style;
#[cfg(all(not(feature = "material"), not(feature = "simple"), feature = "fluent"))]
pub use fluent as style;
#[cfg(all(not(feature = "material"), not(feature = "simple"), not(feature = "fluent"), feature = "cupertino"))]
pub use cupertino as style;
#[cfg(all(not(feature = "material"), not(feature = "simple"), not(feature = "fluent"), not(feature = "cupertino"), feature = "materialyou"))]
pub use materialyou as style;
#[cfg(all(not(feature = "material"), not(feature = "simple"), not(feature = "fluent"), not(feature = "cupertino"), not(feature = "materialyou"), feature = "material2"))]
pub use material2 as style;
#[cfg(all(not(feature = "material"), not(feature = "simple"), not(feature = "fluent"), not(feature = "cupertino"), not(feature = "materialyou"), not(feature = "material2"), feature = "materialp"))]
pub use materialp as style;

/// The repository's Roboto Flex as sans-serif, the default (DIL's tests/regress's
/// `mob::load_font()`, mobile-1123/mobile_font.h): what the review suites measure and
/// draw text with.
pub fn mob_font() {
    thread_local! {
        static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if DONE.replace(true) {
        return; // once, as DIL's: the faces stay
    }
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/dil/fonts/roboto-flex/");
    let reg = rdil_render::font::load_file(&format!("{dir}RobotoFlex-Regular.ttf"));
    if reg.is_none() {
        return;
    }
    let (med, bold) = (rdil_render::font::load_file(&format!("{dir}RobotoFlex-Medium.ttf")), rdil_render::font::load_file(&format!("{dir}RobotoFlex-Bold.ttf")));
    rdil_render::font::register_face("sans-serif", rdil_render::font::WEIGHT_NORMAL, false, reg);
    if med.is_some() {
        rdil_render::font::register_face("sans-serif", 500, false, med);
    }
    if bold.is_some() {
        rdil_render::font::register_face("sans-serif", 700, false, bold);
    }
    rdil_render::font::set_default_family("sans-serif");
    rdil_render::font::set_default(reg, 16.0);
}

/// The machine's Arial (Liberation Sans on Linux; the Mac's own Arial) as the default face: what the suites measure text with.
pub fn install_font() {
    let (regular, bold) = if cfg!(target_os = "linux") {
        // (metric-compatible with Arial, and on every desktop distribution)
        let dir = "/usr/share/fonts/truetype/liberation/";
        (format!("{dir}LiberationSans-Regular.ttf"), format!("{dir}LiberationSans-Bold.ttf"))
    } else if cfg!(target_os = "macos") {
        // Apple ships Arial itself
        let dir = "/System/Library/Fonts/Supplemental/";
        (format!("{dir}Arial.ttf"), format!("{dir}Arial Bold.ttf"))
    } else {
        let dir = format!("{}\\Fonts\\", std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string()));
        (format!("{dir}arial.ttf"), format!("{dir}arialbd.ttf"))
    };
    let regular = rdil_render::font::load_file(&regular);
    rdil_render::font::register_face("Arial", 400, false, regular);
    rdil_render::font::register_face("Arial", 700, false, rdil_render::font::load_file(&bold));
    rdil_render::font::set_default(regular, 16.0);
    rdil_render::font::set_default_family("Arial");
}
