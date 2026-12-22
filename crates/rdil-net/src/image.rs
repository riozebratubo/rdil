//! `Image { source: "https://..." }` (DIL's dil_net_image.cpp): installs the runtime's
//! picture fetcher, a GET on the decode worker. A plain http:// picture is fetched only
//! when `allow_cleartext` says so for its URL: the app's policy.

use crate::{send_blocking, Error, Method, Request};
use std::sync::Mutex;

const CONNECT_MS: i32 = 15000;
const READ_MS: i32 = 20000;

static ALLOW: Mutex<Option<fn(&str) -> bool>> = Mutex::new(None);

fn fetch_image(url: &str) -> Result<Vec<u8>, String> {
    let mut r = Request::new(Method::Get, url);
    r.connect_timeout_ms = CONNECT_MS;
    r.read_timeout_ms = READ_MS;
    let allow = *ALLOW.lock().unwrap_or_else(|p| p.into_inner());
    if url.starts_with("http://") && allow.is_some_and(|f| f(url)) {
        r.tls.allow_cleartext = true;
    }
    let resp = send_blocking(&r, Default::default());
    if resp.error != Error::None {
        return Err(if resp.message.is_empty() { "the request failed".to_string() } else { resp.message });
    }
    if !(200..300).contains(&resp.status) {
        return Err(format!("HTTP {}", resp.status));
    }
    Ok(resp.body)
}

/// Installs the fetcher (DIL's enable_image_urls).
pub fn enable_image_urls(allow_cleartext: Option<fn(&str) -> bool>) {
    *ALLOW.lock().unwrap_or_else(|p| p.into_inner()) = allow_cleartext;
    rdil_ui::pictures::set_image_url_fetcher(Some(fetch_image));
}
