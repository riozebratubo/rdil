//! Dynamic layouts from data (DIL's dil::dyn, dil/dyn): what is not the item tree's own --
//! documents built into trees (doc.rs), signed documents (sign.rs), documents fetched
//! (net.rs). The trees, the store, the registry and Host are rdil-ui's `dynamic` module.

pub mod net;
pub mod sign;

pub use net::{allow_network, build_signed, fetch, sig_url};

pub use sign::{clear_trusted_key, ed25519_sign, ed25519_verify, has_trusted_key, set_trusted_key, sha512, sign_document, verify_signature};
