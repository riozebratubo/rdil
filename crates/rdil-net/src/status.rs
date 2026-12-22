//! Reachability, the portable half (DIL's dil_net_status.cpp): what the network under the
//! app is doing, asked of the platform only when it says something moved, and told to the
//! watchers only when the answer differs from what they were last told.
//!
//! The state is the frame thread's (the `Cx`'s, D31); the platform's "something moved"
//! may come from any thread and only sets a flag and wakes the host.

use crate::backend;
use rdil_ui::screen::app;
use rdil_ui::Cx;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transport {
    #[default]
    Unknown,
    None,
    Wifi,
    Cellular,
    Ethernet,
    Bluetooth,
    Vpn,
    Other,
}

/// "wifi", "cellular", ...
pub fn transport_name(t: Transport) -> &'static str {
    match t {
        Transport::Unknown => "unknown",
        Transport::None => "none",
        Transport::Wifi => "wifi",
        Transport::Cellular => "cellular",
        Transport::Ethernet => "ethernet",
        Transport::Bluetooth => "bluetooth",
        Transport::Vpn => "vpn",
        Transport::Other => "other",
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Reachability {
    pub online: bool,
    pub metered: bool,
    pub transport: Transport,
    /// what the platform said rather than a guess
    pub known: bool,
    pub simulated: bool,
}

impl Default for Reachability {
    fn default() -> Self {
        Reachability { online: true, metered: false, transport: Transport::Unknown, known: false, simulated: false }
    }
}

/// Only the three facts count.
impl PartialEq for Reachability {
    fn eq(&self, o: &Reachability) -> bool {
        self.online == o.online && self.metered == o.metered && self.transport == o.transport
    }
}

impl Reachability {
    /// "wifi", "cellular, metered", "offline", "unknown".
    pub fn summary(&self) -> String {
        let mut s = if !self.online {
            "offline".to_string()
        } else if matches!(self.transport, Transport::Unknown | Transport::None) {
            if self.known { "online" } else { "unknown" }.to_string()
        } else {
            transport_name(self.transport).to_string()
        };
        if self.online && self.metered {
            s.push_str(", metered");
        }
        if self.simulated {
            s.push_str(" (simulated)");
        }
        s
    }
}

type Handler = std::rc::Rc<std::cell::RefCell<dyn FnMut(&mut Cx, &Reachability)>>;

#[derive(Default)]
struct State {
    real: Reachability,
    simulated: Reachability,
    simulating: bool,
    announced: Reachability,
    watchers: Vec<(i32, Handler)>,
    next_id: i32,
    watching: bool,
    pinned: bool,
    hook_installed: bool,
    visible: bool,
}

/// Set by the platform from any thread; cleared on the frame thread.
static DIRTY: AtomicBool = AtomicBool::new(false);
static WAKE: Mutex<Option<rdil_core::post::Poster<Cx>>> = Mutex::new(None);

fn platform_changed() {
    DIRTY.store(true, Ordering::Relaxed);
    let p = WAKE.lock().unwrap_or_else(|p| p.into_inner()).clone();
    if let Some(p) = p {
        p.post(|_| {}); // a frame, whose top looks at the flag
    }
}

fn st(cx: &mut Cx) -> &mut State {
    cx.module::<State>()
}

fn effective(s: &State) -> Reachability {
    if !s.simulating {
        return s.real;
    }
    Reachability { simulated: true, ..s.simulated }
}

fn tell_watchers(cx: &mut Cx, now: Reachability) {
    st(cx).announced = now;
    // a copy: a handler may add or drop a watcher; each is looked for again first
    let copy: Vec<(i32, Handler)> = st(cx).watchers.clone();
    for (id, f) in copy {
        if st(cx).watchers.iter().any(|w| w.0 == id) {
            (f.borrow_mut())(cx, &now);
        }
    }
}

fn refresh(cx: &mut Cx) {
    let mut fresh = Reachability::default();
    if (backend::current().reachability)(&mut fresh) {
        fresh.known = true;
        st(cx).real = fresh;
    }
    let now = effective(st(cx));
    if now != st(cx).announced {
        tell_watchers(cx, now);
    }
}

fn visible_now(cx: &Cx) -> bool {
    matches!(app::state(cx), app::State::Active | app::State::Inactive)
}

/// The frame thread's end, at the top of every frame.
fn status_pump(cx: &mut Cx) {
    let vis = visible_now(cx);
    if vis != st(cx).visible {
        st(cx).visible = vis;
        (backend::current().reachability_foreground)(vis);
    }
    if !DIRTY.swap(false, Ordering::Relaxed) {
        return;
    }
    refresh(cx);
}

fn start_watching(cx: &mut Cx) {
    if st(cx).watching {
        return;
    }
    st(cx).watching = true;
    if !st(cx).hook_installed {
        st(cx).hook_installed = true;
        rdil_core::FrameHost::frame_tasks(cx).add(status_pump);
        use rdil_core::PostHost;
        let p = cx.posted().poster();
        *WAKE.lock().unwrap_or_else(|p| p.into_inner()) = Some(p);
    }
    let mut first = Reachability::default();
    if (backend::current().reachability)(&mut first) {
        first.known = true;
        st(cx).real = first;
    }
    let e = effective(st(cx));
    st(cx).announced = e;
    (backend::current().watch_reachability)(platform_changed);
    let vis = visible_now(cx);
    st(cx).visible = vis;
    (backend::current().reachability_foreground)(vis);
}

fn stop_watching(cx: &mut Cx) {
    if !st(cx).watching {
        return;
    }
    st(cx).watching = false;
    (backend::current().unwatch_reachability)();
    DIRTY.store(false, Ordering::Relaxed);
}

/// The network right now: the first call asks and starts watching; after that a read of
/// what the watcher last saw. Frame thread.
pub fn status(cx: &mut Cx) -> Reachability {
    st(cx).pinned = true;
    start_watching(cx);
    effective(st(cx))
}

/// Asked of the platform now, on any thread, with nothing started. A simulated answer is
/// the answer here too (`simulated` given by the frame thread's last simulate_status).
pub fn status_now() -> Reachability {
    if let Some(r) = *SIMULATED.lock().unwrap_or_else(|p| p.into_inner()) {
        return r;
    }
    let mut r = Reachability::default();
    if (backend::current().reachability)(&mut r) {
        r.known = true;
    }
    r
}

/// What simulate_status said, for status_now on other threads.
static SIMULATED: Mutex<Option<Reachability>> = Mutex::new(None);

/// Hear about changes; the handler is called once at once with the network now.
pub fn watch_status(cx: &mut Cx, on_change: impl FnMut(&mut Cx, &Reachability) + 'static) -> i32 {
    start_watching(cx);
    let s = st(cx);
    if s.next_id == 0 {
        s.next_id = 1;
    }
    let id = s.next_id;
    s.next_id += 1;
    let f: Handler = std::rc::Rc::new(std::cell::RefCell::new(on_change));
    s.watchers.push((id, f.clone()));
    let now = effective(st(cx));
    (f.borrow_mut())(cx, &now);
    id
}

pub fn unwatch_status(cx: &mut Cx, watch: i32) {
    let s = st(cx);
    if let Some(i) = s.watchers.iter().position(|w| w.0 == watch) {
        s.watchers.remove(i);
    }
    if s.watchers.is_empty() && !s.pinned {
        stop_watching(cx);
    }
}

/// Say what the network is, whatever the platform thinks (the preview panel's switches,
/// a test).
pub fn simulate_status(cx: &mut Cx, r: Reachability) {
    let s = st(cx);
    s.simulated = Reachability { simulated: true, ..r };
    s.simulating = true;
    *SIMULATED.lock().unwrap_or_else(|p| p.into_inner()) = Some(effective(s));
    let now = effective(s);
    if now != s.announced {
        tell_watchers(cx, now);
    } else {
        st(cx).announced = now;
    }
}

/// Back to the platform's own answer.
pub fn use_real_status(cx: &mut Cx) {
    st(cx).simulating = false;
    *SIMULATED.lock().unwrap_or_else(|p| p.into_inner()) = None;
    if !st(cx).watching {
        start_watching(cx);
        let e = effective(st(cx));
        if e != st(cx).announced {
            tell_watchers(cx, e);
        }
        return;
    }
    refresh(cx);
}

#[cfg(windows)]
pub(crate) mod win32 {
    use super::{Reachability, Transport};
    use rdil_sys::netstatus as ns;

    pub fn reachability(out: &mut Reachability) -> bool {
        let Some(n) = ns::now() else { return false };
        out.online = n.online;
        out.metered = n.metered;
        out.transport = match n.kind {
            None => Transport::None,
            Some(ns::Kind::Unknown) => Transport::Unknown,
            Some(ns::Kind::Wifi) => Transport::Wifi,
            Some(ns::Kind::Ethernet) => Transport::Ethernet,
            Some(ns::Kind::Cellular) => Transport::Cellular,
            Some(ns::Kind::Vpn) => Transport::Vpn,
            Some(ns::Kind::Other) => Transport::Other,
        };
        true
    }

    pub fn watch(changed: fn()) {
        ns::watch(changed);
    }

    pub fn unwatch() {
        ns::unwatch();
    }
}

/// Android's half (DIL's dil_net_status_android.cpp): ConnectivityManager for what the
/// network is now, and a thread on the netlink route socket to hear it change -- or, where
/// the kernel refuses an app that socket (Android 11+), a look every 2 s while the app is
/// on screen and none while it is not.
#[cfg(target_os = "android")]
pub(crate) mod android {
    use super::{Reachability, Transport};
    use rdil_sys::android::jni::{Env, Global, Val};
    use rdil_sys::netlink::{self, RouteWatch, WakePipe};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    const TRANSPORT_CELLULAR: i32 = 0;
    const TRANSPORT_WIFI: i32 = 1;
    const TRANSPORT_BLUETOOTH: i32 = 2;
    const TRANSPORT_ETHERNET: i32 = 3;
    const TRANSPORT_VPN: i32 = 4;
    const NOT_METERED: i32 = 11;
    const INTERNET: i32 = 12;
    const VALIDATED: i32 = 16;
    const POLL_MS: i32 = 2000;

    fn log_on() -> bool {
        let v = rdil_sys::android::ndk::system_property("debug.dil.net");
        !v.is_empty() && !v.starts_with('0')
    }

    fn note(text: &str) {
        if log_on() {
            rdil_sys::android::ndk::log_write(rdil_sys::android::ndk::Priority::Info, "dilnet", text);
        }
    }

    /// The ConnectivityManager, asked for once there is a context (three tries).
    fn manager(env: &Env) -> Option<&'static Global> {
        static M: OnceLock<Global> = OnceLock::new();
        static TRIES: Mutex<i32> = Mutex::new(0);
        if let Some(m) = M.get() {
            return Some(m);
        }
        let mut tries = TRIES.lock().unwrap_or_else(|p| p.into_inner());
        if *tries >= 3 {
            return None;
        }
        let a = rdil_sys::android::glue::activity()?;
        *tries += 1;
        let name = env.jstring("connectivity")?;
        let m = env.obj(&a.object, c"getSystemService", c"(Ljava/lang/String;)Ljava/lang/Object;", &[Val::L(&name)])?;
        let g = env.global(&m)?;
        Some(M.get_or_init(|| g))
    }

    pub fn reachability(out: &mut Reachability) -> bool {
        let Some(env) = Env::here() else { return false };
        let Some(cm) = manager(&env) else { return false };
        let network = env.obj(cm, c"getActiveNetwork", c"()Landroid/net/Network;", &[]);
        if rdil_sys::android::jni::take_thrown().is_some() {
            return false; // no ACCESS_NETWORK_STATE, most likely
        }
        let Some(network) = network else {
            (out.online, out.metered, out.transport) = (false, false, Transport::None);
            return true;
        };
        let caps = env.obj(cm, c"getNetworkCapabilities", c"(Landroid/net/Network;)Landroid/net/NetworkCapabilities;", &[Val::L(&network)]);
        if rdil_sys::android::jni::take_thrown().is_some() {
            return false;
        }
        let Some(caps) = caps else {
            (out.online, out.metered, out.transport) = (true, false, Transport::Unknown);
            return true;
        };
        let cap = |c: i32| env.boolean(&caps, c"hasCapability", c"(I)Z", &[Val::I(c)]).unwrap_or(false);
        let tr = |t: i32| env.boolean(&caps, c"hasTransport", c"(I)Z", &[Val::I(t)]).unwrap_or(false);
        out.online = cap(INTERNET) && cap(VALIDATED);
        out.metered = !cap(NOT_METERED);
        out.transport = if tr(TRANSPORT_VPN) {
            Transport::Vpn
        } else if tr(TRANSPORT_WIFI) {
            Transport::Wifi
        } else if tr(TRANSPORT_CELLULAR) {
            Transport::Cellular
        } else if tr(TRANSPORT_ETHERNET) {
            Transport::Ethernet
        } else if tr(TRANSPORT_BLUETOOTH) {
            Transport::Bluetooth
        } else if out.online {
            Transport::Other
        } else {
            Transport::None
        };
        let _ = rdil_sys::android::jni::take_thrown();
        true
    }

    struct Watch {
        pipe: Arc<WakePipe>,
        stop: Arc<AtomicBool>,
        polling: bool,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
    static FOREGROUND: AtomicBool = AtomicBool::new(true);

    pub fn watch(changed: fn()) {
        let mut w = WATCH.lock().unwrap_or_else(|p| p.into_inner());
        if w.is_some() {
            return;
        }
        let Some(pipe) = WakePipe::new().map(Arc::new) else {
            note("reachability: no pipe, so no watch; status() is whatever it was");
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let nl = RouteWatch::open(false);
        let polling = nl.is_none();
        let (p, s) = (pipe.clone(), stop.clone());
        let thread = if let Some(nl) = nl {
            note("reachability: watching the netlink route socket");
            std::thread::Builder::new().name("dil-net-status".into()).spawn(move || {
                while !s.load(Ordering::Relaxed) {
                    let woke = netlink::wait(Some(&nl), &p, -1);
                    if woke.failed || s.load(Ordering::Relaxed) {
                        break;
                    }
                    if !woke.changed {
                        continue;
                    }
                    // a change comes as a burst: let it settle (up to 400 ms) before asking
                    for _ in 0..4 {
                        let more = netlink::wait(Some(&nl), &p, 100);
                        if more.poked && s.load(Ordering::Relaxed) {
                            return;
                        }
                        if !more.changed {
                            break;
                        }
                    }
                    changed();
                }
            })
        } else {
            note(&format!("reachability: this kernel will not let an app bind a netlink route socket; asking every {POLL_MS} ms while the app is on screen, and not at all while it is not"));
            std::thread::Builder::new().name("dil-net-status".into()).spawn(move || {
                while !s.load(Ordering::Relaxed) {
                    let front = FOREGROUND.load(Ordering::Relaxed);
                    let woke = netlink::wait(None, &p, if front { POLL_MS } else { -1 });
                    if woke.failed || s.load(Ordering::Relaxed) {
                        break;
                    }
                    if FOREGROUND.load(Ordering::Relaxed) {
                        changed();
                    }
                }
            })
        };
        *w = Some(Watch { pipe, stop, polling, thread: thread.ok() });
    }

    pub fn unwatch() {
        let Some(mut w) = WATCH.lock().unwrap_or_else(|p| p.into_inner()).take() else { return };
        w.stop.store(true, Ordering::Relaxed);
        w.pipe.poke();
        if let Some(t) = w.thread.take() {
            let _ = t.join();
        }
    }

    pub fn foreground(visible: bool) {
        FOREGROUND.store(visible, Ordering::Relaxed);
        if visible {
            if let Some(w) = WATCH.lock().unwrap_or_else(|p| p.into_inner()).as_ref().filter(|w| w.polling) {
                w.pipe.poke();
            }
        }
    }
}

/// Linux's half (DIL's dil_net_status_linux.cpp): NetworkManager over D-Bus where it
/// answers (its State, Connectivity and Metered), else the kernel's routing table (a
/// default route whose interface is up). The watch is one thread on an rtnetlink socket
/// (links, addresses, routes) and NetworkManager's signals.
#[cfg(all(target_os = "linux", not(target_os = "android")))]
pub(crate) mod linux {
    use super::{Reachability, Transport};
    use rdil_dbus::{Connection, Message, Value};
    use rdil_sys::netlink::{self, RouteWatch, WakePipe};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const NM: &str = "org.freedesktop.NetworkManager";
    const NM_PATH: &str = "/org/freedesktop/NetworkManager";

    struct Nm {
        bus: Option<Connection>,
        retry: Option<Instant>,
    }

    static NM_STATE: Mutex<Nm> = Mutex::new(Nm { bus: None, retry: None });

    fn transport_of_nm(t: &str) -> Transport {
        match t {
            "802-3-ethernet" => Transport::Ethernet,
            "802-11-wireless" => Transport::Wifi,
            "gsm" | "cdma" => Transport::Cellular,
            "bluetooth" => Transport::Bluetooth,
            "vpn" | "wireguard" | "tun" => Transport::Vpn,
            "" => Transport::Unknown,
            _ => Transport::Other,
        }
    }

    /// True when NetworkManager answered (a short blocking call; a failure waits 30 s).
    fn query_nm(out: &mut Reachability) -> bool {
        let mut nm = NM_STATE.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        if nm.retry.is_some_and(|r| now < r) {
            return false;
        }
        let give_up = |nm: &mut Nm| {
            nm.bus = None;
            nm.retry = Some(now + Duration::from_secs(30));
            false
        };
        if nm.bus.as_ref().is_none_or(|b| !b.connected()) {
            match Connection::system() {
                Ok(b) => nm.bus = Some(b),
                Err(_) => return give_up(&mut nm),
            }
        }
        let mut call = Message::call(NM, NM_PATH, "org.freedesktop.DBus.Properties", "GetAll", vec![Value::Str(NM.into())]);
        call.flags |= rdil_dbus::NO_AUTO_START;
        let Some(bus) = nm.bus.as_mut() else { return false };
        let reply = match bus.call(call, 1500) {
            Ok(r) => r,
            Err(_) => return give_up(&mut nm),
        };
        if reply.is_error() || reply.body.is_empty() {
            nm.retry = Some(now + Duration::from_secs(30));
            return false;
        }
        let props = &reply.body[0];
        let Some(state) = props.get("State").and_then(|v| v.uint()) else { return false };
        // 70 global, 60 site ...; connectivity 4 full, 3 limited, 2 portal, 1 none, 0 unknown
        let k = props.get("Connectivity").and_then(|v| v.uint()).unwrap_or(0);
        out.online = k == 4 || (k == 0 && state >= 60);
        let m = props.get("Metered").and_then(|v| v.uint()).unwrap_or(0);
        out.metered = m == 1 || m == 3;
        out.transport = if out.online { transport_of_nm(props.get("PrimaryConnectionType").and_then(|v| v.str()).unwrap_or("")) } else { Transport::None };
        if out.online && out.transport == Transport::Unknown {
            out.transport = Transport::Other;
        }
        true
    }

    fn read_small(path: &str) -> String {
        std::fs::read_to_string(path).map(|s| s.lines().next().unwrap_or("").trim_end().to_string()).unwrap_or_default()
    }

    fn transport_of_interface(name: &str) -> Transport {
        let base = format!("/sys/class/net/{name}");
        let exists = |p: &str| std::path::Path::new(&format!("{base}/{p}")).exists();
        let starts = |ps: &[&str]| ps.iter().any(|p| name.starts_with(p));
        if exists("wireless") || exists("phy80211") {
            Transport::Wifi
        } else if exists("tun_flags") || starts(&["tun", "tap", "wg", "ppp", "vpn", "ipsec", "tailscale"]) {
            Transport::Vpn
        } else if starts(&["ww", "rmnet", "wwan"]) || std::fs::read_to_string(format!("{base}/device/uevent")).is_ok_and(|u| u.contains("DEVTYPE=wwan")) {
            Transport::Cellular
        } else if starts(&["bnep"]) {
            Transport::Bluetooth
        } else if starts(&["veth", "docker", "br-", "virbr"]) {
            Transport::Other
        } else {
            Transport::Ethernet
        }
    }

    /// The best default route's interface that is up and has a carrier.
    fn default_route_interface() -> Option<String> {
        let mut best: Option<(String, i32)> = None;
        for (name, metric) in netlink::default_routes() {
            let base = format!("/sys/class/net/{name}");
            let oper = read_small(&format!("{base}/operstate"));
            let carrier = read_small(&format!("{base}/carrier"));
            if (!oper.is_empty() && oper != "up" && oper != "unknown") || carrier == "0" {
                continue;
            }
            if best.as_ref().is_none_or(|(_, m)| metric < *m) {
                best = Some((name, metric));
            }
        }
        best.map(|(n, _)| n)
    }

    pub fn reachability(out: &mut Reachability) -> bool {
        let mut nm = Reachability::default();
        if query_nm(&mut nm) {
            (out.online, out.metered, out.transport) = (nm.online, nm.metered, nm.transport);
            return true;
        }
        match default_route_interface() {
            Some(i) => (out.online, out.metered, out.transport) = (true, false, transport_of_interface(&i)),
            None => (out.online, out.metered, out.transport) = (false, false, Transport::None),
        }
        true
    }

    struct Watch {
        pipe: Arc<WakePipe>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    static WATCH: Mutex<Option<Watch>> = Mutex::new(None);

    pub fn watch(changed: fn()) {
        let mut w = WATCH.lock().unwrap_or_else(|p| p.into_inner());
        if w.is_some() {
            return;
        }
        let Some(pipe) = WakePipe::new().map(Arc::new) else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let (p, s) = (pipe.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("dil-net-status".into()).spawn(move || {
            let nl = RouteWatch::open(true);
            // NetworkManager's signals, when it is there
            let mut bus = Connection::system().ok().filter(|b| b.connected());
            if let Some(b) = bus.as_mut() {
                let has = b.call(Message::call("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", vec![Value::Str(NM.into())]), 1000);
                if has.ok().is_some_and(|r| !r.is_error() && r.body.first().and_then(|v| v.bool()) == Some(true)) {
                    b.add_match(&format!("type='signal',sender='{NM}',path='{NM_PATH}'"));
                } else {
                    bus = None;
                }
            }
            while !s.load(Ordering::Relaxed) {
                let fd = bus.as_ref().filter(|b| b.connected()).map_or(-1, |b| b.fd());
                let woke = netlink::wait_with(nl.as_ref(), &p, fd, -1);
                if woke.failed || s.load(Ordering::Relaxed) {
                    break;
                }
                let mut moved = woke.changed;
                if woke.extra {
                    if let Some(b) = bus.as_mut() {
                        if !b.dispatch().is_empty() {
                            moved = true;
                        }
                        if !b.connected() {
                            bus = None;
                        }
                    }
                }
                if !moved {
                    continue;
                }
                // a change comes as a burst: wait for 250 ms of quiet
                loop {
                    let more = netlink::wait(nl.as_ref(), &p, 250);
                    if more.poked && s.load(Ordering::Relaxed) {
                        return;
                    }
                    if !more.changed {
                        break;
                    }
                }
                changed();
            }
        });
        *w = Some(Watch { pipe, stop, thread: thread.ok() });
    }

    pub fn unwatch() {
        let Some(mut w) = WATCH.lock().unwrap_or_else(|p| p.into_inner()).take() else { return };
        w.stop.store(true, Ordering::Relaxed);
        w.pipe.poke();
        if let Some(t) = w.thread.take() {
            let _ = t.join();
        }
    }
}

/// macOS's half (DIL's dil_net_status_apple.mm): Network.framework's path monitor.
#[cfg(target_os = "macos")]
pub(crate) mod apple {
    use super::{Reachability, Transport};
    use rdil_sys::macos::network as nw;

    pub fn reachability(out: &mut Reachability) -> bool {
        let Some(p) = nw::now() else { return false };
        out.online = p.online;
        out.metered = p.metered;
        out.transport = match p.kind {
            nw::Kind::None => Transport::None,
            nw::Kind::Wifi => Transport::Wifi,
            nw::Kind::Wired => Transport::Ethernet,
            nw::Kind::Cellular => Transport::Cellular,
            nw::Kind::Other => Transport::Other,
            nw::Kind::Unknown => Transport::Unknown,
        };
        true
    }

    pub fn watch(changed: fn()) {
        nw::watch(Some(changed));
    }

    pub fn unwatch() {
        nw::watch(None);
    }
}
