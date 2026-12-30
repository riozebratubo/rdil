// What the PC's program and the firmware share: the screen, the faces its text is in, and
// its glyphs made ahead of time when the build was given them.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

pub use thermostat::Thermostat;

/// (a tolerant build's list, which this build has no use for)
const _: &[&str] = DIL_NOT_COMPILED;

/// The app's faces, carried in the program: there are no system fonts to look for. Cut to
/// the characters thermostat.dil writes (build.rs).
pub fn fonts() {
    rdil_host_embedded::add_font("RobotoFlex-Regular", 400, include_bytes!(concat!(env!("OUT_DIR"), "/RobotoFlex-Regular.ttf")));
    rdil_host_embedded::add_font("RobotoFlex-Medium", 500, include_bytes!(concat!(env!("OUT_DIR"), "/RobotoFlex-Medium.ttf")));
    rdil_host_embedded::add_font("RobotoFlex-Bold", 700, include_bytes!(concat!(env!("OUT_DIR"), "/RobotoFlex-Bold.ttf")));
    // glyphs made ahead of time (THERMOSTAT_GLYPHS at build time: main.rs's --bake-glyphs)
    #[cfg(thermostat_glyphs)]
    rdil_host_embedded::add_glyphs(Some(include_bytes!(env!("THERMOSTAT_GLYPHS"))));
}
