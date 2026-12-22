//! The suite's screens, compiled with reflection: what a test finds elements and spies on
//! signals through.

fn main() {
    rdilc::build::screens(&["harness-selftest.dil", "counter.dil", "held_toggle.dil", "content_to.dil", "counter.test.dil", "helper_return.test.dil", "steps.test.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
