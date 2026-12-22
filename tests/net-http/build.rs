//! ws_element.dil, the screen the WebSocket { } suite drives (with the controls library's
//! web_socket.dil, which declares the element).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(&["ws_element.dil"], &rdilc::build::Options { hooks: true, ..Default::default() });
}
