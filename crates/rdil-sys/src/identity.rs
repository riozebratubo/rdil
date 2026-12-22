//! The app's own id, process-wide (DIL's platform::app_id()): the Linux host's D-Bus name
//! and .desktop id, the Mac's bundle id. Set by the host as it starts; what keeps things on
//! the app's behalf (rdil-secret's keyring and Keychain entries) files them under it.

use std::sync::RwLock;

static ID: RwLock<String> = RwLock::new(String::new());

pub fn set_app_id(id: &str) {
    *ID.write().unwrap_or_else(|e| e.into_inner()) = id.to_string();
}

/// "" until a host has said.
pub fn app_id() -> String {
    ID.read().unwrap_or_else(|e| e.into_inner()).clone()
}
