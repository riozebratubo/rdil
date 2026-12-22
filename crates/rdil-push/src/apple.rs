//! rdil-push on the Mac (DIL's dil_push_apple.mm): APNs through rdil-sys's macos/apns.rs.

use rdil_sys::macos::apns::{self, Push};

fn token(t: String) {
    crate::deliver_token(&t);
}

fn message(p: Push) {
    crate::deliver_message(crate::Message { id: String::new(), from: String::new(), title: p.title, body: p.body, data: p.data });
}

/// On the frame thread (the main thread on the Mac), once.
pub(crate) fn start() {
    if !apns::start(token, message) {
        rdil_core::log::error("dil.push", "no application delegate to hear APNs on");
    }
}
