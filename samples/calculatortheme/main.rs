// calculatortheme: the app's entry (DIL's main.cpp, converted by dil2rdil).
//
// dil_start() brings the platform up and calls the closure, as DIL's host calls
// dil_main(); run() builds the screen and does not return until the app is closed.

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

// the calculator sample's engine (DIL's INCLUDES ../calculator)
#[path = "../calculator/calc.rs"]
mod calc;

#[allow(unused_mut, unused_variables, unreachable_code, clippy::all)]
fn main() -> std::process::ExitCode {
    dil_start(|app| {
        // (the rand key's generator seeds itself from the clock: calc.rs, as main.cpp's srand)
        app.run::<calculatortheme::CalculatorTheme>()
    })
}
