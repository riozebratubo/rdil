//! DIL's tests/runtime-json-struct json_struct_probe.dil, compiled by rdilc, and a struct
//! of the app's own Rust that joins with `json_fields!`.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

use std::collections::BTreeMap;

/// A struct of the app's own: the fields named are written under their own names, and one
/// under another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Server {
    pub host: String,
    pub port: i32,
    pub seen: u64,
    pub load: f32,
    pub limits: BTreeMap<String, i32>,
    /// not in the JSON at all
    pub scratch: i32,
}

rdil_ui::json_fields!(Server { host, port as "tcpPort", seen, load, limits });
