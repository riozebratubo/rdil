//! DIL's tests/guide-fixes as rdilc wrote them (build.rs): the compiler cases that must
//! compile, as one app (no two name the same component), and c09 with --accessibility as
//! one of its own; and the runtime probes (runtime/), with hooks and accessibility.

#[allow(warnings, clippy::all)]
pub mod plain {
    include!(concat!(env!("OUT_DIR"), "/plain/dil_app.rs"));
}

#[allow(warnings, clippy::all)]
pub mod a11y {
    include!(concat!(env!("OUT_DIR"), "/a11y/dil_app.rs"));
}

#[allow(warnings, clippy::all)]
pub mod rt {
    include!(concat!(env!("OUT_DIR"), "/rt/dil_app.rs"));
}
