//! What other apps hand this one (DIL's dil_inbound.cpp): links that
//! open it (the app's LINKS: rdilc's `links`), and what is shared to it (SHARE_IN).
//! Platform-free: each host delivers what its system gave it, and the app (or the
//! `Inbound { }` element, [`InboundObject`]) listens. Everything runs on the frame thread,
//! whose state this is (DIL's is the process's); what arrives before anything listens is
//! kept and handed to the first listener -- the link that started the app included, which
//! launch_url() also reads at any time.

use std::cell::RefCell;

/// One share: text (and a subject), and files copied where the app can read them, with
/// their MIME types in the same order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shared {
    pub text: String,
    pub subject: String,
    pub files: Vec<String>,
    pub mime_types: Vec<String>,
}

type OnLink = Box<dyn FnMut(&str)>;
type OnShare = Box<dyn FnMut(&Shared)>;

#[derive(Default)]
struct State {
    launch: String,
    links: Vec<(i32, Option<OnLink>)>,
    shares: Vec<(i32, Option<OnShare>)>,
    pending_links: Vec<String>,
    pending_shares: Vec<Shared>,
    schemes: Vec<String>,
    next: i32,
}

thread_local! {
    static ST: RefCell<State> = RefCell::new(State::default());
}

fn st<R>(f: impl FnOnce(&mut State) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

/// The link that started the app ("" when nothing did).
pub fn launch_url() -> String {
    st(|s| s.launch.clone())
}

/// Listens; what arrived before is handed over now.
pub fn add_link_listener(f: impl FnMut(&str) + 'static) -> i32 {
    let (id, pending) = st(|s| {
        s.next += 1;
        s.links.push((s.next, Some(Box::new(f))));
        (s.next, std::mem::take(&mut s.pending_links))
    });
    for u in pending {
        call_link(id, &u);
    }
    id
}

pub fn remove_link_listener(id: i32) {
    st(|s| s.links.retain(|l| l.0 != id));
}

pub fn add_share_listener(f: impl FnMut(&Shared) + 'static) -> i32 {
    let (id, pending) = st(|s| {
        s.next += 1;
        s.shares.push((s.next, Some(Box::new(f))));
        (s.next, std::mem::take(&mut s.pending_shares))
    });
    for x in pending {
        call_share(id, &x);
    }
    id
}

pub fn remove_share_listener(id: i32) {
    st(|s| s.shares.retain(|l| l.0 != id));
}

/// One listener, taken out while it runs (it may add or remove listeners).
fn call_link(id: i32, url: &str) {
    let Some(mut f) = st(|s| s.links.iter_mut().find(|l| l.0 == id).and_then(|l| l.1.take())) else { return };
    f(url);
    st(|s| {
        if let Some(l) = s.links.iter_mut().find(|l| l.0 == id) {
            l.1 = Some(f);
        }
    });
}

fn call_share(id: i32, x: &Shared) {
    let Some(mut f) = st(|s| s.shares.iter_mut().find(|l| l.0 == id).and_then(|l| l.1.take())) else { return };
    f(x);
    st(|s| {
        if let Some(l) = s.shares.iter_mut().find(|l| l.0 == id) {
            l.1 = Some(f);
        }
    });
}

/// The host's: a link arrived; `at_launch` when it is what started the app.
pub fn deliver_link(url: &str, at_launch: bool) {
    if url.is_empty() {
        return;
    }
    rdil_core::log::info("dil", &format!("inbound: link {url}{}", if at_launch { " (launch)" } else { "" }));
    let ids = st(|s| {
        if at_launch && s.launch.is_empty() {
            s.launch = url.to_string();
        }
        if s.links.is_empty() {
            s.pending_links.push(url.to_string());
        }
        s.links.iter().map(|l| l.0).collect::<Vec<i32>>()
    });
    for id in ids {
        call_link(id, url);
    }
}

/// The host's: a share arrived.
pub fn deliver_shared(x: Shared) {
    rdil_core::log::info("dil", &format!("inbound: share, {} chars of text, {} files", x.text.len(), x.files.len()));
    let ids = st(|s| s.shares.iter().map(|l| l.0).collect::<Vec<i32>>());
    if ids.is_empty() {
        st(|s| s.pending_shares.push(x));
        return;
    }
    for id in ids {
        call_share(id, &x);
    }
}

/// The schemes LINKS declared ("myapp"), from the app's start-up code.
pub fn set_link_schemes(schemes: &[&str]) {
    st(|s| s.schemes.extend(schemes.iter().map(|x| x.to_ascii_lowercase())));
}

pub fn link_schemes() -> Vec<String> {
    st(|s| s.schemes.clone())
}

/// Whether a command-line argument is one of the app's links rather than a file
/// ("C:\\file" is a drive, not a scheme).
pub fn is_link(arg: &str) -> bool {
    let Some(colon) = arg.find(':') else { return false };
    if colon < 2 {
        return false;
    }
    let scheme = arg[..colon].to_ascii_lowercase();
    st(|s| s.schemes.contains(&scheme))
}

/// For a test: the state as at start.
pub fn reset() {
    st(|s| *s = State::default());
}

// ---- the element's class (dil_inbound_object.cpp) ----

type Slots<A> = RefCell<Vec<Box<dyn Fn(A)>>>;
/// what `shared` carries: the text, the files, their types
type Carried = (String, Vec<String>, Vec<String>);
type OnShared = Box<dyn Fn(String, Vec<String>, Vec<String>)>;

#[derive(Default)]
struct Seen {
    last_url: RefCell<String>,
    links: std::cell::Cell<i32>,
    last_text: RefCell<String>,
    last_subject: RefCell<String>,
    last_files: RefCell<Vec<String>>,
    shares: std::cell::Cell<i32>,
    on_link: Slots<String>,
    on_shared: Slots<Carried>,
    /// what came before a handler was connected (the launch link: the element is made,
    /// then its handlers connected), handed over as one is -- DIL listens a frame later
    held_links: RefCell<Vec<String>>,
    held_shares: RefCell<Vec<Carried>>,
}

/// The class controls/inbound/inbound.dil names: listens from the moment it is made, so
/// the link that started the app reaches the element that wants it.
pub struct InboundObject {
    seen: std::rc::Rc<Seen>,
    ids: (i32, i32),
}

impl Default for InboundObject {
    fn default() -> InboundObject {
        let seen = std::rc::Rc::new(Seen::default());
        let w = std::rc::Rc::downgrade(&seen);
        let link = add_link_listener(move |url| {
            if let Some(s) = w.upgrade() {
                *s.last_url.borrow_mut() = url.to_string();
                s.links.set(s.links.get() + 1);
                if s.on_link.borrow().is_empty() {
                    s.held_links.borrow_mut().push(url.to_string());
                }
                for f in s.on_link.borrow().iter() {
                    f(url.to_string());
                }
            }
        });
        let w = std::rc::Rc::downgrade(&seen);
        let share = add_share_listener(move |x| {
            if let Some(s) = w.upgrade() {
                *s.last_text.borrow_mut() = x.text.clone();
                *s.last_subject.borrow_mut() = x.subject.clone();
                *s.last_files.borrow_mut() = x.files.clone();
                s.shares.set(s.shares.get() + 1);
                let carried = (x.text.clone(), x.files.clone(), x.mime_types.clone());
                if s.on_shared.borrow().is_empty() {
                    s.held_shares.borrow_mut().push(carried.clone());
                }
                for f in s.on_shared.borrow().iter() {
                    f(carried.clone());
                }
            }
        });
        InboundObject { seen, ids: (link, share) }
    }
}

impl Drop for InboundObject {
    fn drop(&mut self) {
        remove_link_listener(self.ids.0);
        remove_share_listener(self.ids.1);
    }
}

#[allow(non_snake_case)]
impl InboundObject {
    pub fn getLaunchUrl(&self) -> String {
        launch_url()
    }
    pub fn getLastUrl(&self) -> String {
        self.seen.last_url.borrow().clone()
    }
    pub fn getLinkCount(&self) -> i32 {
        self.seen.links.get()
    }
    pub fn getLastText(&self) -> String {
        self.seen.last_text.borrow().clone()
    }
    pub fn getLastSubject(&self) -> String {
        self.seen.last_subject.borrow().clone()
    }
    pub fn getLastFiles(&self) -> Vec<String> {
        self.seen.last_files.borrow().clone()
    }
    pub fn getShareCount(&self) -> i32 {
        self.seen.shares.get()
    }
    pub fn on_link_opened(&self, f: Box<dyn Fn(String)>) {
        for u in std::mem::take(&mut *self.seen.held_links.borrow_mut()) {
            f(u);
        }
        self.seen.on_link.borrow_mut().push(f);
    }
    pub fn on_shared(&self, f: OnShared) {
        for (t, fs, ms) in std::mem::take(&mut *self.seen.held_shares.borrow_mut()) {
            f(t, fs, ms);
        }
        self.seen.on_shared.borrow_mut().push(Box::new(move |(t, fs, ms)| f(t, fs, ms)));
    }
}

/// LINKS' words as schemes: "myapp:" is one; an https link is not (the system's verified
/// links, a phone's).
pub fn schemes_of(links: &[String]) -> Vec<String> {
    links.iter().filter(|l| !l.starts_with("http://") && !l.starts_with("https://")).map(|l| l.trim_end_matches(':').trim_end_matches("//").trim_end_matches(':').to_ascii_lowercase()).filter(|s| !s.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn links_wait_for_a_listener_and_launch_is_kept() {
        reset();
        set_link_schemes(&["MyApp"]);
        assert!(is_link("myapp://open/1"));
        assert!(is_link("MYAPP:x"));
        assert!(!is_link("C:\\file.txt"));
        assert!(!is_link("other:x"));
        deliver_link("myapp://first", true);
        deliver_link("myapp://second", false);
        assert_eq!(launch_url(), "myapp://first");
        let got = Rc::new(RefCell::new(Vec::new()));
        let g = got.clone();
        let id = add_link_listener(move |u| g.borrow_mut().push(u.to_string()));
        assert_eq!(*got.borrow(), vec!["myapp://first", "myapp://second"]);
        deliver_link("myapp://third", true);
        assert_eq!(launch_url(), "myapp://first", "the first launch link stays");
        assert_eq!(got.borrow().len(), 3);
        remove_link_listener(id);
        deliver_link("myapp://kept", false);
        assert_eq!(got.borrow().len(), 3);
        assert_eq!(schemes_of(&["myapp:".into(), "https://example.com/app".into(), "other".into()]), vec!["myapp", "other"]);
    }

    #[test]
    fn shares_wait_too_and_the_element_hears() {
        reset();
        deliver_shared(Shared { text: "hi".into(), files: vec!["a.png".into()], mime_types: vec!["image/png".into()], ..Default::default() });
        let el = InboundObject::default();
        assert_eq!(el.getShareCount(), 1, "the share before it was made");
        assert_eq!(el.getLastFiles(), vec!["a.png".to_string()]);
        let held = Rc::new(RefCell::new(0));
        let h = held.clone();
        el.on_shared(Box::new(move |t, _, _| {
            assert_eq!(t, "hi");
            *h.borrow_mut() += 1;
        }));
        assert_eq!(*held.borrow(), 1, "handed over as the handler connected");
        let heard = Rc::new(RefCell::new(String::new()));
        let h = heard.clone();
        el.on_link_opened(Box::new(move |u| *h.borrow_mut() = u));
        deliver_link("x://y", false);
        assert_eq!(*heard.borrow(), "x://y");
        assert_eq!((el.getLinkCount(), el.getLastUrl()), (1, "x://y".to_string()));
        drop(el);
        deliver_link("x://z", false);
    }
}
