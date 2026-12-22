//! dilc's .req front end (dil_req_ast.h, dil_req_parser.cpp, dil_req_sema.cpp): requests
//! declared the way a .dil declares a screen, parsed, resolved and checked. emit.rs
//! writes the Rust classes and http.rs the .http and curl files (dil_req_emit.cpp).

pub mod ast;
pub mod emit;
pub mod http;
pub mod parser;
pub mod sema;

/// The namespace a .req's own structs go in: the file's stem as an identifier (dilc's
/// req_file_ns()).
pub fn req_file_ns(input: &str) -> String {
    let stem = std::path::Path::new(input).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // byte by byte, as dilc's loop over a std::string: a non-ASCII letter is several '_'
    let mut ns: String = stem.bytes().map(|c| if c.is_ascii_alphanumeric() || c == b'_' { c as char } else { '_' }).collect();
    if ns.is_empty() || ns.as_bytes()[0].is_ascii_digit() {
        ns.insert(0, '_');
    }
    ns
}
