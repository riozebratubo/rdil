//! rdil-push: push messages through Firebase Cloud Messaging (DIL's dil/push; the
//! app's PUSH and PUSH_CONFIG, the facade's `push` feature).
//!
//! ```ignore
//! rdil_push::set_token_hook(cx, Some(|cx, token| send_to_my_server(cx, token)));
//! rdil_push::set_message_hook(cx, Some(|cx, m| show(cx, &m.get("chat"))));
//! rdil_push::subscribe("news");
//! ```
//!
//! Android: dil.DilFcm (FirebaseMessaging), DilFcmService (a FirebaseMessagingService that
//! queues what arrives and tells the native side) and DilFcmInit (initializes FirebaseApp
//! from the app's google-services.json, generated into DilFcmConfig at build time); the
//! Firebase artifacts are pinned in fcm_artifacts.txt. A message with a notification part
//! that arrives with the app in the background is shown by the system; its tap reaches
//! rdil-notify's taps with source "push".
//!
//! The Mac: APNs (rdil-sys's macos/apns.rs, D92 stage 4): the token, data pushes, and a
//! notification's tap with source "push" as on Android. APNs has no topics: subscribe()
//! says so in the log. The app needs the aps-environment entitlement (a provisioning
//! profile). Elsewhere available() is false.

use rdil_ui::Cx;
use std::sync::Mutex;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "macos")]
mod apple;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    /// FCM's message id
    pub id: String,
    /// the sender, or "/topics/<name>"
    pub from: String,
    /// the notification part, when it had one
    pub title: String,
    pub body: String,
    pub data: Vec<(String, String)>,
}

impl Message {
    /// The value of one data key, or "".
    pub fn get(&self, key: &str) -> String {
        self.data.iter().find(|kv| kv.0 == key).map(|kv| kv.1.clone()).unwrap_or_default()
    }
}

type TokenHook = fn(&mut Cx, &str);
type MessageHook = fn(&mut Cx, &Message);

struct State {
    token: String,
    token_new: bool,
    pending: Vec<Message>,
    token_hook: Option<TokenHook>,
    message_hook: Option<MessageHook>,
    started: bool,
    poster: Option<rdil_core::post::Poster<Cx>>,
}

static STATE: Mutex<State> = Mutex::new(State { token: String::new(), token_new: false, pending: Vec::new(), token_hook: None, message_hook: None, started: false, poster: None });

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(|p| p.into_inner()))
}

fn start_once(cx: &mut Cx) {
    let first = state(|s| {
        let first = !s.started;
        s.started = true;
        if s.poster.is_none() {
            s.poster = Some(rdil_core::PostHost::posted(cx).poster());
        }
        first
    });
    if first {
        #[cfg(target_os = "android")]
        android::start();
        #[cfg(target_os = "macos")]
        apple::start();
    }
}

fn drain(cx: &mut Cx) {
    let (th, mh, token, msgs) = state(|s| {
        let token_new = s.token_new && s.token_hook.is_some();
        if token_new {
            s.token_new = false;
        }
        let msgs = if s.message_hook.is_some() { std::mem::take(&mut s.pending) } else { Vec::new() };
        (s.token_hook.filter(|_| token_new), s.message_hook, s.token.clone(), msgs)
    });
    if let Some(h) = th {
        h(cx, &token);
    }
    if let Some(h) = mh {
        for m in &msgs {
            h(cx, m);
        }
    }
    if th.is_some() || !msgs.is_empty() {
        cx.tree.want_next_frame();
    }
}

fn post_drain() {
    if let Some(p) = state(|s| s.poster.clone()) {
        p.post(drain);
    }
}

/// Whether this build has FCM (PUSH) and its classes are in the APK.
pub fn available() -> bool {
    #[cfg(target_os = "android")]
    return android::available();
    #[cfg(target_os = "macos")]
    return true;
    #[cfg(not(any(target_os = "android", target_os = "macos")))]
    false
}

/// The registration token, once FCM has given one ("" before).
pub fn token(cx: &mut Cx) -> String {
    start_once(cx);
    state(|s| s.token.clone())
}

/// Told the token now (when there is one) and each time it changes.
pub fn set_token_hook(cx: &mut Cx, hook: Option<TokenHook>) {
    state(|s| {
        s.token_hook = hook;
        if !s.token.is_empty() {
            s.token_new = true; // the one we have, to the new hook
        }
    });
    start_once(cx);
    drain(cx);
}

/// Each message that arrives while the app runs, and the ones that came while it did not.
pub fn set_message_hook(cx: &mut Cx, hook: Option<MessageHook>) {
    state(|s| s.message_hook = hook);
    start_once(cx);
    drain(cx);
}

pub fn subscribe(topic: &str) {
    #[cfg(target_os = "android")]
    android::call_topic(c"subscribe", topic);
    #[cfg(target_os = "macos")]
    rdil_core::log::info("dil.push", &format!("APNs has no topics ({topic}): the app's server sends to the token"));
    let _ = topic;
}

pub fn unsubscribe(topic: &str) {
    #[cfg(target_os = "android")]
    android::call_topic(c"unsubscribe", topic);
    let _ = topic;
}

pub fn delete_token() {
    state(|s| s.token.clear());
    #[cfg(target_os = "android")]
    android::call_ctx(c"deleteToken");
    #[cfg(target_os = "macos")]
    rdil_sys::macos::apns::stop();
}

/// For backends: a token (any thread).
pub fn deliver_token(token: &str) {
    let changed = state(|s| {
        if s.token == token {
            return false;
        }
        s.token = token.to_string();
        s.token_new = true;
        true
    });
    if changed {
        post_drain();
    }
}

/// For backends: a message (any thread).
pub fn deliver_message(m: Message) {
    state(|s| s.pending.push(m));
    post_drain();
}

/// FCM's data as DilFcmService writes it: "key=value" lines, `\n` and `\\` escaped.
pub fn parse_data(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.split('\n') {
        let (mut k, mut v, mut in_value) = (String::new(), String::new(), false);
        let mut chars = line.chars();
        while let Some(mut c) = chars.next() {
            if c == '\\' {
                if let Some(n) = chars.next() {
                    c = if n == 'n' { '\n' } else { n };
                }
            } else if c == '=' && !in_value {
                in_value = true;
                continue;
            }
            if in_value { v.push(c) } else { k.push(c) }
        }
        if in_value {
            out.push((k, v));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_lines_read_back() {
        let d = parse_data("chat=42\nnote=a\\nb\\=c\nnoequals\nkey\\=x=y");
        assert_eq!(d, vec![("chat".into(), "42".into()), ("note".into(), "a\nb=c".into()), ("key=x".into(), "y".into())]);
        let m = Message { data: d, ..Message::default() };
        assert_eq!(m.get("chat"), "42");
        assert_eq!(m.get("none"), "");
    }
}
