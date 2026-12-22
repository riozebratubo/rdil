//! The live inspector's server, in a debug build (DIL's dil/debug/dil_inspect.cpp, D88).
//!
//! A debug build (`build.ps1 -Debug`, `build.sh --debug`, rdbg's own builds) has rdilc's glue
//! call [`install`], which starts a small server beside the screen that rdbg (or DILdbg, or
//! tools/gaps2/inspect_probe.py) talks to while the app runs -- not only while it is stopped
//! at a break. A release build never calls it, so none of this is linked there.
//!
//! ```text
//! desktop  127.0.0.1, the first free port from 47321 (DIL_INSPECT_PORT moves it)
//! Android  the abstract socket "dil-inspect-<package>", which needs no INTERNET
//!          permission; reached with adb forward tcp:<port> localabstract:dil-inspect-<package>
//! ```
//!
//! One JSON object a line each way. A request carries "id" and "op"; its answer carries the
//! same "id" and "ok". What the app says unasked (a picked element) carries "ev" instead. The
//! ops, all run on the frame thread between frames, are DIL's:
//!
//! ```text
//! hello                     {app, pid, scale}
//! tree                      {root}: every item, {node, kind, kinds, id, text, x, y, w, h, visible, children}
//! props    {node}           {props: [{name, type, value, editable, from}]}
//! set      {node, name, value}      a property, from text (JSON for a struct)
//! highlight {node|null}     the app outlines that item in the frames it draws
//! pick     {on}             the next press selects what is under it ({ev:"picked", node}),
//!                           and does not reach the app
//! counts                    {frame: {...}, components: [{path, name}]}
//! snapshot                  {state: [{path, component, name, type, value}]}: every property a
//!                           component's setter takes, of the screen and every component in it
//! restore  {state}          the same back; {restored, dropped}
//! ```
//!
//! A node is the item's id as hex text. A node no longer in the tree answers
//! {ok:false, error:"gone"}.
//!
//! The hosts call [`frame`] once a frame with their screen (a look at one empty slot when
//! nothing was installed), the overlay's paint calls [`paint`] last, and `route_input` asks
//! [`press_filter`] before a press goes anywhere.

use crate::item::ItemId;
use crate::reflect::{self, CompRef, Reflect, Value, ValueType};
use crate::registry::AnyComponent;
use crate::values::{Color, Ctx, Vec2};
use crate::Cx;
use rdil_core::post::{PostHost, Poster};
use rdil_json::Value as Json;
use rdil_render::draw::{Corners, DrawList, Flush};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

// ---- what the socket threads share with the frame thread ----

/// One client's connection, desktop or phone.
enum Conn {
    #[cfg(not(target_os = "android"))]
    Tcp(std::net::TcpStream),
    #[cfg(target_os = "android")]
    Unix(std::os::unix::net::UnixStream),
}

impl Conn {
    fn try_clone(&self) -> Option<Conn> {
        match self {
            #[cfg(not(target_os = "android"))]
            Conn::Tcp(s) => s.try_clone().ok().map(Conn::Tcp),
            #[cfg(target_os = "android")]
            Conn::Unix(s) => s.try_clone().ok().map(Conn::Unix),
        }
    }
    fn shutdown(&self) {
        let _ = match self {
            #[cfg(not(target_os = "android"))]
            Conn::Tcp(s) => s.shutdown(std::net::Shutdown::Both),
            #[cfg(target_os = "android")]
            Conn::Unix(s) => s.shutdown(std::net::Shutdown::Both),
        };
    }
    fn write_all(&mut self, b: &[u8]) -> std::io::Result<()> {
        match self {
            #[cfg(not(target_os = "android"))]
            Conn::Tcp(s) => s.write_all(b),
            #[cfg(target_os = "android")]
            Conn::Unix(s) => s.write_all(b),
        }
    }
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(not(target_os = "android"))]
            Conn::Tcp(s) => s.read(b),
            #[cfg(target_os = "android")]
            Conn::Unix(s) => s.read(b),
        }
    }
}

struct Shared {
    /// request lines, from the socket thread
    inbox: Mutex<VecDeque<String>>,
    /// the newest client, which answers go to; a number so a reader ending knows whether
    /// it is still the current one
    client: Mutex<Option<(u64, Conn)>>,
    port: AtomicI32,
    poster: Poster<Cx>,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
/// [`install`] ran.
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// What [`frame`], [`paint`] and [`press_filter`] call, set by [`install`] only: an app that
/// never installs (every release build) reaches none of the server through them, so none
/// of it is linked there.
struct Hooks {
    frame: fn(&mut Cx, Option<&mut (dyn AnyComponent + '_)>),
    paint: fn(&Cx, &Ctx, &mut DrawList),
    press: fn(&mut Cx, ItemId, f32, f32) -> bool,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

fn set_hooks() {
    let _ = HOOKS.set(Hooks { frame: frame_now, paint: paint_now, press: press_now });
}

fn shared() -> Option<&'static Arc<Shared>> {
    SHARED.get()
}

fn send_line(line: &str) {
    let Some(s) = shared() else { return };
    let mut c = s.client.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, conn)) = c.as_mut() {
        let mut out = line.as_bytes().to_vec();
        out.push(b'\n');
        let _ = conn.write_all(&out);
    }
}

/// One client's requests, line by line, until it goes -- or a newer one takes its place,
/// which shuts this one down.
fn read_client(s: Arc<Shared>, serial: u64, mut conn: Conn) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = match conn.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        buf.extend_from_slice(&chunk[..n]);
        while let Some(nl) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=nl).collect();
            let line = String::from_utf8_lossy(&line[..line.len() - 1]).trim_end_matches('\r').to_string();
            if !line.is_empty() {
                s.inbox.lock().unwrap_or_else(|e| e.into_inner()).push_back(line);
            }
        }
        s.poster.wake();
    }
    let mut c = s.client.lock().unwrap_or_else(|e| e.into_inner());
    if c.as_ref().is_some_and(|(k, _)| *k == serial) {
        *c = None;
    }
}

/// Accepts for as long as the app runs. One inspector at a time, the newest.
fn take_client(s: &Arc<Shared>, conn: Conn, serial: u64) {
    let Some(reader) = conn.try_clone() else { return };
    {
        let mut c = s.client.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, old)) = c.as_ref() {
            old.shutdown(); // its reader sees the end
        }
        *c = Some((serial, conn));
    }
    let s2 = s.clone();
    std::thread::spawn(move || read_client(s2, serial, reader));
}

#[cfg(not(target_os = "android"))]
fn listen_now(s: &Arc<Shared>) -> bool {
    let base: i32 = std::env::var("DIL_INSPECT_PORT").ok().and_then(|p| p.trim().parse().ok()).unwrap_or(47321);
    let Some((l, port)) = (base..base + 10).find_map(|p| std::net::TcpListener::bind(("127.0.0.1", u16::try_from(p).ok()?)).ok().map(|l| (l, p))) else {
        return false;
    };
    s.port.store(port, Ordering::Release);
    rdil_core::log::info("dil", &format!("inspect: listening on 127.0.0.1:{port}"));
    let s = s.clone();
    std::thread::spawn(move || {
        let mut serial = 0;
        for c in l.incoming().flatten() {
            serial += 1;
            take_client(&s, Conn::Tcp(c), serial);
        }
    });
    true
}

#[cfg(target_os = "android")]
fn package_name() -> String {
    let b = std::fs::read("/proc/self/cmdline").unwrap_or_default();
    let name = String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(&[])).into_owned();
    // a service process: "pkg:remote"
    name.split(':').next().unwrap_or("").to_string()
}

#[cfg(target_os = "android")]
fn listen_now(s: &Arc<Shared>) -> bool {
    use std::os::android::net::SocketAddrExt;
    let name = format!("dil-inspect-{}", package_name());
    // abstract: no file, no permission
    let Ok(addr) = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes()) else { return false };
    let Ok(l) = std::os::unix::net::UnixListener::bind_addr(&addr) else { return false };
    s.port.store(-1, Ordering::Release);
    rdil_core::log::info("dil", &format!("inspect: listening on @{name}"));
    let s = s.clone();
    std::thread::spawn(move || {
        let mut serial = 0;
        for c in l.incoming().flatten() {
            serial += 1;
            take_client(&s, Conn::Unix(c), serial);
        }
    });
    true
}

// ---- the frame thread's own state ----

#[derive(Default)]
struct Frame {
    /// the last frame's scale
    scale: f32,
    highlight: Option<ItemId>,
    picking: bool,
}

thread_local! {
    static FRAME: RefCell<Frame> = RefCell::new(Frame::default());
}

/// Starts the server, once (rdilc's glue for a debug build calls it from the app's
/// `dil_init_modules`). Nothing until then: a release build never calls it.
pub fn install(cx: &mut Cx) {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let s = Arc::new(Shared { inbox: Mutex::new(VecDeque::new()), client: Mutex::new(None), port: AtomicI32::new(0), poster: cx.posted().poster() });
    let _ = SHARED.set(s.clone());
    set_hooks();
    if !listen_now(&s) {
        rdil_core::log::info("dil", "inspect: could not listen; the live inspector is off");
    }
}

/// For a test: what [`install`] does but the socket, so Pick and the outline can be driven
/// through [`set_picking`] and [`highlighted`] with no client.
#[doc(hidden)]
pub fn install_without_server(cx: &mut Cx) {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = SHARED.set(Arc::new(Shared { inbox: Mutex::new(VecDeque::new()), client: Mutex::new(None), port: AtomicI32::new(0), poster: cx.posted().poster() }));
    set_hooks();
}

/// The `pick` op's work: the next press selects what is under it.
#[doc(hidden)]
pub fn set_picking(on: bool) {
    FRAME.with(|f| f.borrow_mut().picking = on);
}

/// What the outline is drawn round (a pick, or the `highlight` op), and whether a pick is
/// still waiting for its press.
#[doc(hidden)]
pub fn highlighted() -> (Option<ItemId>, bool) {
    FRAME.with(|f| {
        let f = f.borrow();
        (f.highlight, f.picking)
    })
}

/// The port it listens on (desktop), -1 on a phone's abstract socket, 0 when it is not
/// listening.
pub fn port() -> i32 {
    shared().map_or(0, |s| s.port.load(Ordering::Acquire))
}

/// What came in since the last frame, answered (DIL's frame-task hook `drain`). The hosts
/// call it every frame, before the screen is built, with the screen they hold.
pub fn frame(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>) {
    if let Some(h) = HOOKS.get() {
        (h.frame)(cx, screen);
    }
}

fn frame_now(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>) {
    let Some(s) = shared() else { return };
    let scale = cx.scale();
    FRAME.with(|f| f.borrow_mut().scale = scale);
    let lines: Vec<String> = std::mem::take(&mut *s.inbox.lock().unwrap_or_else(|e| e.into_inner())).into();
    if lines.is_empty() {
        return;
    }
    let mut screen = screen;
    for line in lines {
        let answer = match rdil_json::parse(&line) {
            Ok(req) if req.is_object() => handle(cx, screen.as_deref_mut(), &req),
            _ => {
                let mut bad = rdil_json::object();
                bad.set("ok", false.into());
                bad.set("error", "not a JSON object".into());
                bad
            }
        };
        send_line(&answer.dump());
    }
}

// ---- nodes ----

fn node_of(it: ItemId) -> String {
    format!("{:x}", it.to_bits())
}

/// The live item a node names, or None: never an id taken on trust.
fn find_node(cx: &Cx, root: ItemId, node: &str) -> Option<ItemId> {
    let want = u64::from_str_radix(node.trim(), 16).ok()?;
    let mut hit = None;
    walk(cx, root, &mut |it| {
        if hit.is_none() && it.to_bits() == want {
            hit = Some(it);
        }
    });
    hit
}

fn walk(cx: &Cx, it: ItemId, f: &mut dyn FnMut(ItemId)) {
    let Some(n) = cx.tree.get(it) else { return };
    f(it);
    for &k in n.kids() {
        walk(cx, k, f);
    }
}

/// Every element id, by item, through every component reachable from the screen.
fn collect_ids(cx: &mut Cx, r: &dyn Reflect, ids: &mut HashMap<ItemId, &'static str>, depth: usize) {
    if depth > 64 {
        return;
    }
    let ti = r.type_info();
    let mut inner: Vec<CompRef> = Vec::new();
    for (i, e) in ti.elements.iter().enumerate() {
        if !e.id.is_empty()
            && let Some(it) = r.element_at(i)
        {
            ids.entry(it).or_insert(e.id);
        }
        if let Some(c) = r.instance_at(i) {
            inner.push(c);
        }
    }
    for c in inner {
        c.with(cx, |k, cx| collect_ids(cx, &*k, ids, depth + 1));
    }
}

fn tree_of(cx: &Cx, it: ItemId, ids: &HashMap<ItemId, &'static str>, scale: f32) -> Json {
    let mut n = rdil_json::object();
    let Some(node) = cx.tree.get(it) else { return n };
    n.set("node", node_of(it).into());
    let kinds = cx.tree.kinds_of(it);
    n.set("kind", kinds.first().copied().unwrap_or("Item").into());
    let mut ks = rdil_json::array();
    for k in kinds {
        ks.push((*k).into());
    }
    n.set("kinds", ks);
    if let Some(id) = ids.get(&it) {
        n.set("id", (*id).into());
    }
    if cx.tree.has_kind(it, "Text")
        && let Some(t) = cx.tree.text(it)
    {
        n.set("text", t.text.as_str().into());
    }
    let k = if scale > 0.0 { scale } else { 1.0 };
    let f = node.frame;
    n.set("x", ((f.x / k) as f64).into());
    n.set("y", ((f.y / k) as f64).into());
    n.set("w", ((f.w / k) as f64).into());
    n.set("h", ((f.h / k) as f64).into());
    n.set("visible", node.visible.into());
    let mut kids = rdil_json::array();
    for &c in node.kids() {
        kids.push(tree_of(cx, c, ids, scale));
    }
    n.set("children", kids);
    n
}

// ---- values, as JSON ----

fn to_json(v: &Value) -> Json {
    match v {
        Value::Int(i) => (*i).into(),
        Value::Real(r) => (*r).into(),
        Value::Bool(b) => (*b).into(),
        Value::String(s) => s.as_str().into(),
        Value::Color(_) | Value::Enum { .. } => reflect::value_text(v).into(),
        Value::Struct(fs) => {
            let mut o = rdil_json::object();
            for (name, x) in fs {
                o.set(name, to_json(x));
            }
            o
        }
    }
}

fn hex_color(s: &str) -> Option<Color> {
    let h = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if h.len() != 6 && h.len() != 8 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(h.get(i * 2..i * 2 + 2)?, 16).ok();
    Some(Color::rgba(byte(0)?, byte(1)?, byte(2)?, if h.len() == 8 { byte(3)? } else { 255 }))
}

/// `j` into a Value of `ty`; `like` is the value it has now, for a struct's field names.
fn from_json(j: &Json, ty: ValueType, like: Option<&Value>) -> Option<Value> {
    let num = |j: &Json| if j.is_string() { j.str().trim().parse::<f64>().ok() } else if j.is_number() { Some(j.to_double(0.0)) } else { None };
    match ty {
        ValueType::Int => num(j).map(|v| Value::Int(v as i32)),
        ValueType::Real => num(j).map(Value::Real),
        ValueType::Bool => Some(Value::Bool(if j.is_string() { matches!(j.str(), "true" | "1") } else { j.to_bool(false) })),
        ValueType::String => Some(Value::String(if j.is_string() { j.str().to_string() } else { j.dump() })),
        ValueType::Color => j.is_string().then(|| hex_color(j.str())).flatten().map(Value::Color),
        // the generated from_value takes an enum by its name (after any "Type.") or number
        ValueType::Enum => {
            if j.is_number() {
                Some(Value::Int(j.to_int(0) as i32))
            } else {
                let n = j.str();
                Some(Value::String(n.rsplit('.').next().unwrap_or(n).to_string()))
            }
        }
        ValueType::Struct => {
            let Some(Value::Struct(now)) = like else { return None };
            if !j.is_object() {
                return None;
            }
            let fields = now.iter().map(|(name, cur)| (*name, if j.has(name) { from_json(j.get(name), cur.ty(), Some(cur)).unwrap_or_else(|| cur.clone()) } else { cur.clone() })).collect();
            Some(Value::Struct(fields))
        }
    }
}

/// Text typed into the inspector, as JSON when it reads as JSON, else a string.
fn parse_text(v: &Json) -> Json {
    if !v.is_string() {
        return v.clone();
    }
    rdil_json::parse(v.str()).unwrap_or_else(|_| v.clone())
}

// ---- the ops ----

/// The component whose root `it` is: the screen itself for its root, else the one tagged
/// there.
enum Owner {
    Screen,
    Inner(CompRef),
    None,
}

fn owner_of(cx: &Cx, screen_root: Option<ItemId>, it: ItemId) -> Owner {
    if Some(it) == screen_root {
        return Owner::Screen;
    }
    cx.tree.component_of(it).map_or(Owner::None, Owner::Inner)
}

fn with_owner<R>(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>, owner: &Owner, f: impl FnOnce(&mut dyn Reflect, &mut Cx) -> R) -> Option<R> {
    match owner {
        Owner::Screen => screen.and_then(|s| s.reflect_mut()).map(|r| f(r, cx)),
        Owner::Inner(c) => c.with(cx, f),
        Owner::None => None,
    }
}

fn props_of(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>, root: Option<ItemId>, it: ItemId, scale: f32) -> Json {
    let mut list = rdil_json::array();
    let mut seen: Vec<&'static str> = Vec::new();
    let owner = owner_of(cx, root, it);
    let declared: Vec<(&'static str, &'static str, ValueType, Value, bool)> = with_owner(cx, screen, &owner, |r, _| {
        let ti = r.type_info();
        ti.props.iter().filter_map(|p| r.prop(p.name).map(|v| (ti.name, p.name, p.ty, v, !p.readonly && p.settable))).collect()
    })
    .unwrap_or_default();
    for (from, name, ty, v, editable) in declared {
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let mut e = rdil_json::object();
        e.set("name", name.into());
        e.set("type", ty.name().into());
        e.set("value", to_json(&v));
        e.set("editable", editable.into());
        e.set("from", from.into());
        list.push(e);
    }
    let Some(node) = cx.tree.get(it) else { return list };
    let kinds: Vec<&'static str> = cx.tree.kinds_of(it).to_vec();
    let tables = kinds.iter().map(|k| (*k, reflect::element_props(k))).chain(std::iter::once(("Item", reflect::common_props())));
    for (from, props) in tables {
        for p in props {
            if seen.contains(&p.name) {
                continue;
            }
            let Some(mut v) = (p.get)(&cx.tree, node) else { continue };
            seen.push(p.name);
            if p.length && scale > 0.0 {
                v = match v {
                    Value::Real(r) => Value::Real(r / scale as f64),
                    Value::Int(i) => Value::Real(i as f64 / scale as f64),
                    v => v,
                };
            }
            let mut e = rdil_json::object();
            e.set("name", p.name.into());
            e.set("type", p.ty.name().into());
            e.set("value", to_json(&v));
            e.set("editable", p.set.is_some().into());
            e.set("from", from.into());
            list.push(e);
        }
    }
    list
}

fn set_prop(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>, root: Option<ItemId>, it: ItemId, name: &str, value: &Json, scale: f32) -> Result<(), String> {
    let v = parse_text(value);
    let owner = owner_of(cx, root, it);
    let c = frame_ctx(cx);
    let declared = with_owner(cx, screen, &owner, |r, cx| {
        let p = r.type_info().find_prop(name)?;
        if p.readonly || !p.settable {
            return Some(Err("readonly".to_string()));
        }
        let now = r.prop(name);
        let Some(x) = from_json(&v, p.ty, now.as_ref()) else { return Some(Err(format!("not a {}", p.ty.name()))) };
        Some(if r.set_prop(cx, &c, name, &x) { Ok(()) } else { Err(format!("not a {}", p.ty.name())) })
    })
    .flatten();
    if let Some(r) = declared {
        return r;
    }
    let kinds: Vec<&'static str> = cx.tree.kinds_of(it).to_vec();
    for props in kinds.iter().map(|k| reflect::element_props(k)).chain(std::iter::once(reflect::common_props())) {
        let Some(p) = props.iter().find(|p| p.name == name) else { continue };
        // a field of another kind of element than this one: the next table may have it
        if cx.tree.get(it).and_then(|n| (p.get)(&cx.tree, n)).is_none() {
            continue;
        }
        let Some(set) = p.set else { return Err("a binding or the layout decides it".to_string()) };
        let Some(mut x) = from_json(&v, p.ty, None) else { return Err(format!("not a {}", p.ty.name())) };
        if p.length {
            x = match x {
                Value::Real(r) => Value::Real(r * scale as f64),
                Value::Int(i) => Value::Int((i as f32 * scale) as i32),
                x => x,
            };
        }
        set(&mut cx.tree, it, &x);
        cx.tree.repaint_all();
        return Ok(());
    }
    Err(format!("no property '{name}'"))
}

/// A context for a setter outside a frame: the scale the context has.
fn frame_ctx(cx: &Cx) -> Ctx {
    Ctx { scale: cx.scale(), ..Ctx::default() }
}

/// Every component from the screen down, with its path of element ids ("#3" for one with
/// none), the screen's being "".
fn components(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>, f: &mut dyn FnMut(&mut Cx, &mut dyn Reflect, &str)) {
    let Some(r) = screen.and_then(|s| s.reflect_mut()) else { return };
    visit(cx, r, "", 0, f);
}

fn visit(cx: &mut Cx, r: &mut dyn Reflect, path: &str, depth: usize, f: &mut dyn FnMut(&mut Cx, &mut dyn Reflect, &str)) {
    if depth > 64 {
        return;
    }
    f(cx, r, path);
    let ti = r.type_info();
    let inner: Vec<(String, CompRef)> = (0..ti.elements.len())
        .filter_map(|i| {
            let c = r.instance_at(i)?;
            let id = ti.elements[i].id;
            let step = if id.is_empty() { format!("#{i}") } else { id.to_string() };
            Some((if path.is_empty() { step } else { format!("{path}/{step}") }, c))
        })
        .collect();
    for (p, c) in inner {
        c.with(cx, |k, cx| visit(cx, k, &p, depth + 1, &mut *f));
    }
}

fn snapshot(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>) -> Json {
    let mut state = rdil_json::array();
    components(cx, screen, &mut |_, r, path| {
        let ti = r.type_info();
        for p in ti.props.iter().filter(|p| !p.readonly && p.settable) {
            let Some(v) = r.prop(p.name) else { continue };
            let mut e = rdil_json::object();
            e.set("path", path.into());
            e.set("component", ti.name.into());
            e.set("name", p.name.into());
            e.set("type", p.ty.name().into());
            e.set("value", to_json(&v));
            state.push(e);
        }
    });
    state
}

fn restore(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>, state: &Json) -> Json {
    let c = frame_ctx(cx);
    let (mut restored, mut dropped) = (0, 0);
    let mut by_path: HashMap<String, Vec<&Json>> = HashMap::new();
    for e in state.elements() {
        by_path.entry(e.get("path").str().to_string()).or_default().push(e);
    }
    let mut seen_paths: Vec<String> = Vec::new();
    components(cx, screen, &mut |cx, r, path| {
        let Some(list) = by_path.get(path) else { return };
        seen_paths.push(path.to_string());
        let ti = r.type_info();
        for e in list {
            let p = (ti.name == e.get("component").str()).then(|| ti.find_prop(e.get("name").str())).flatten();
            // renamed or retyped since: it starts fresh, as the preview's reload has it
            let Some(p) = p.filter(|p| !p.readonly && p.settable && e.get("type").str() == p.ty.name()) else {
                dropped += 1;
                continue;
            };
            let now = r.prop(p.name);
            match from_json(e.get("value"), p.ty, now.as_ref()) {
                Some(x) if r.set_prop(cx, &c, p.name, &x) => restored += 1,
                _ => dropped += 1,
            }
        }
    });
    // what had a path no component has now
    for (path, list) in &by_path {
        if !seen_paths.contains(path) {
            dropped += list.len();
        }
    }
    let mut r = rdil_json::object();
    r.set("restored", restored.into());
    r.set("dropped", dropped.into());
    r
}

fn counts(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>) -> Json {
    let mut r = rdil_json::object();
    // rdil counts what its paint cache did (DIL's measure counters are its preview's only)
    let k = cx.tree.paint_cache_counters();
    let mut f = rdil_json::object();
    f.set("paint_replayed", k.replayed.into());
    f.set("paint_recorded", k.recorded.into());
    f.set("paint_culled", k.culled.into());
    r.set("frame", f);
    let mut list = rdil_json::array();
    components(cx, screen, &mut |_, c, path| {
        let mut e = rdil_json::object();
        e.set("path", path.into());
        e.set("name", c.type_info().name.into());
        list.push(e);
    });
    r.set("components", list);
    r
}

fn handle(cx: &mut Cx, screen: Option<&mut (dyn AnyComponent + '_)>, req: &Json) -> Json {
    let op = req.get("op").str().to_string();
    let mut r = rdil_json::object();
    r.set("id", req.get("id").clone());
    r.set("ok", true.into());
    let fail = |mut r: Json, why: &str| {
        r.set("ok", false.into());
        r.set("error", why.into());
        r
    };
    let Some(screen) = screen else { return fail(r, "no screen yet") };
    let root = screen.root();
    let scale = FRAME.with(|f| f.borrow().scale);
    match op.as_str() {
        "hello" => {
            let name = screen.reflect().map_or("", |x| x.type_info().name);
            r.set("app", name.into());
            r.set("pid", std::process::id().into());
            r.set("scale", (scale as f64).into());
            r
        }
        "tree" => {
            let mut ids = HashMap::new();
            if let Some(x) = screen.reflect() {
                collect_ids(cx, x, &mut ids, 0);
            }
            r.set("root", tree_of(cx, root, &ids, scale));
            r
        }
        "props" | "set" | "highlight" => {
            let n = req.get("node");
            if op == "highlight" && n.is_null() {
                FRAME.with(|f| f.borrow_mut().highlight = None);
                cx.tree.repaint_all();
                return r;
            }
            let Some(it) = find_node(cx, root, n.str()) else { return fail(r, "gone") };
            match op.as_str() {
                "props" => {
                    r.set("props", props_of(cx, Some(screen), Some(root), it, scale));
                    r
                }
                "highlight" => {
                    FRAME.with(|f| f.borrow_mut().highlight = Some(it));
                    cx.tree.repaint_all();
                    r
                }
                _ => match set_prop(cx, Some(screen), Some(root), it, req.get("name").str(), req.get("value"), scale) {
                    Ok(()) => r,
                    Err(why) => fail(r, &why),
                },
            }
        }
        "pick" => {
            FRAME.with(|f| f.borrow_mut().picking = req.get("on").to_bool(false));
            r
        }
        "counts" => {
            r.set("counts", counts(cx, Some(screen)));
            r
        }
        "snapshot" => {
            r.set("state", snapshot(cx, Some(screen)));
            r
        }
        "restore" => {
            r.set("result", restore(cx, Some(screen), req.get("state")));
            r
        }
        _ => fail(r, &format!("unknown op '{op}'")),
    }
}

// ---- in the frame ----

/// After the screen and its overlays are drawn: the outline round the item selected.
pub(crate) fn paint(cx: &Cx, c: &Ctx, dl: &mut DrawList) {
    if let Some(h) = HOOKS.get() {
        (h.paint)(cx, c, dl);
    }
}

fn paint_now(cx: &Cx, c: &Ctx, dl: &mut DrawList) {
    let Some(hl) = FRAME.with(|f| f.borrow().highlight) else { return };
    // only while it is still in the tree: an id names one item for good (a generation), so
    // one that is gone reads as nothing
    let Some(n) = cx.tree.get(hl) else {
        FRAME.with(|f| f.borrow_mut().highlight = None);
        return;
    };
    let f = n.frame;
    let (a, b) = (Vec2::new(f.x, f.y), Vec2::new(f.x + f.w, f.y + f.h));
    dl.add_rect_filled(a, b, 0x30FF_8A1E, Corners::default(), Flush::default()); // 0xAABBGGRR
    dl.add_rect(a, b, 0xFFFF_8A1E, Corners::default(), 2.0 * c.scale);
}

/// What is drawn under (x, y), the last met being deeper or drawn over: nothing inside a
/// hidden item, nor in a page its stack is not showing, nor in an item drawn at opacity 0,
/// nor outside a container that clips what it holds.
fn pick_at(cx: &Cx, it: ItemId, x: f32, y: f32, best: &mut Option<ItemId>) {
    let Some(n) = cx.tree.get(it) else { return };
    if !n.visible || !n.laid_out() || n.opacity <= 0.0 {
        return;
    }
    let f = n.frame;
    let inside = x >= f.x && y >= f.y && x < f.x + f.w && y < f.y + f.h;
    if inside {
        *best = Some(it);
    } else if cx.tree.clips(it) {
        return;
    }
    for &k in n.kids() {
        if cx.tree.shows(it, k) {
            pick_at(cx, k, x, y, best);
        }
    }
}

/// A press while picking: the deepest shown item under it is selected, and the app never
/// hears the press. False when not picking.
pub(crate) fn press_filter(cx: &mut Cx, root: ItemId, x: f32, y: f32) -> bool {
    HOOKS.get().is_some_and(|h| (h.press)(cx, root, x, y))
}

fn press_now(cx: &mut Cx, root: ItemId, x: f32, y: f32) -> bool {
    if !FRAME.with(|f| f.borrow().picking) {
        return false;
    }
    let mut best = None;
    pick_at(cx, root, x, y, &mut best);
    FRAME.with(|f| {
        let mut f = f.borrow_mut();
        f.picking = false;
        f.highlight = best;
    });
    let mut ev = rdil_json::object();
    ev.set("ev", "picked".into());
    ev.set("node", best.map_or(Json::Null, |b| node_of(b).into()));
    send_line(&ev.dump());
    cx.tree.repaint_all();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_from_json() {
        assert_eq!(from_json(&"3".into(), ValueType::Int, None), Some(Value::Int(3)));
        assert_eq!(from_json(&2.5f64.into(), ValueType::Real, None), Some(Value::Real(2.5)));
        assert_eq!(from_json(&"true".into(), ValueType::Bool, None), Some(Value::Bool(true)));
        assert_eq!(from_json(&"#ff000080".into(), ValueType::Color, None), Some(Value::Color(Color::rgba(255, 0, 0, 128))));
        assert_eq!(from_json(&"Mode.dark".into(), ValueType::Enum, None), Some(Value::String("dark".into())));
        let like = Value::Struct(vec![("a", Value::Int(1)), ("b", Value::String("x".into()))]);
        let j = rdil_json::parse(r#"{"a": 5}"#).unwrap();
        assert_eq!(from_json(&j, ValueType::Struct, Some(&like)), Some(Value::Struct(vec![("a", Value::Int(5)), ("b", Value::String("x".into()))])));
        assert_eq!(parse_text(&"{\"a\":1}".into()).get("a").to_int(0), 1);
    }
}
