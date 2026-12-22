//! DIL's tests/apps-calculatortheme, compiled by rdilc (build.rs), with the calculator
//! sample's engine its natives call (as the app's main.rs holds it).

#[path = "../../samples/calculator/calc.rs"]
#[allow(warnings, clippy::all)]
mod calc;

#[allow(warnings, clippy::all)]
mod app {
    include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
}
pub use app::*;
