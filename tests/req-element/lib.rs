//! DIL's tests/net-req req_element: the screen (req_element.dil) and the requests it names
//! (req_element.req) compiled by rdilc, and the app type an answer maps into (DIL's
//! req_element_types.h). DIL's Person keeps `city` behind a setter and a getter, which its
//! mapping and `result.city` pick by SFINAE; a Rust mapping writes the field.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

pub mod app {
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Person {
        pub age: i64,
        pub name: String,
        pub score: f64,
        pub active: bool,
        pub city: String,
    }
}
