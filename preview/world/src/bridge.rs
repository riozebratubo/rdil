//! What the preview's panel (preview_panel.dil) reads and calls (DIL's panel_bridge.h,
//! implemented in dil_preview.cpp).
//!
//! The panel runs inside the world's frame, while the world is busy, so nothing here
//! touches the world: the lists are what the world worked out before the panel's build
//! ([`Data`], set by [`set_data`]), and every button and edit is a [`Cmd`] the world runs
//! once the frame is over ([`take`]).
//!
//! The layout editor's calls go to layout_editor.rs: an editor that is not on (an app
//! without the dynamic module, or no --edit-layout) answers nothing. The network line and the
//! requests (R14a) are DIL's: what rdil_net::status says (or the simulation the buttons set),
//! and every block of the app's .req files (rdil_net::req's registry), a field to type into
//! per field of the one picked, a send through prepare_request(), and the log of
//! debug.dil.req's lines (the screen's own requests too).

use crate::preview_panel::{AccessRow, EdDataRow, EdKindRow, EdNodeRow, EdPropRow, LogRow, PanelRow, ReqFieldRow, ReqRow, SlotRow};
use rdil_ui::Cx;
use rdil_ui::model::{ModelId, VecModel};
use std::cell::RefCell;
use std::thread::LocalKey;

/// What a button or an edit in the panel asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    SetProperty(String, String),
    SetGlobal(String, String),
    SetPickedField(String, String),
    PrevComponent,
    NextComponent,
    PrevPreset,
    NextPreset,
    ToggleLandscape,
    ZoomOut,
    ZoomIn,
    ZoomFit,
    Zoom1to1,
    PullFont,
    ClearLog,
    ClearErrors,
    ToggleInspect,
    ToggleFollow,
    ToggleWatch,
    ReloadNow,
    Screenshot,
    /// None: the machine's own again
    SimulateNet(Option<rdil_net::status::Reachability>),
    SendRequest,
    CancelRequest,
}

/// The panel's lists, as the world last worked them out.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub properties: Vec<PanelRow>,
    pub globals: Vec<PanelRow>,
    pub picked_fields: Vec<PanelRow>,
    pub log: Vec<LogRow>,
    pub errors: Vec<LogRow>,
    pub slots: Vec<SlotRow>,
    pub access: Vec<AccessRow>,
}

thread_local! {
    static CMDS: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
    static DATA: RefCell<Data> = RefCell::new(Data::default());
}

fn push(c: Cmd) {
    CMDS.with(|q| q.borrow_mut().push(c));
}

/// What the panel asked for this frame.
pub fn take() -> Vec<Cmd> {
    CMDS.with(|q| std::mem::take(&mut *q.borrow_mut()))
}

pub fn set_data(d: Data) {
    DATA.with(|x| *x.borrow_mut() = d);
}

/// The world is going (a reload): the models it kept are the old context's.
pub fn forget_models() {
    for k in [&PROPS, &GLOBALS, &PICKED] {
        k.with(|m| *m.borrow_mut() = None);
    }
    for k in [&LOG, &ERRORS, &REQ_LOG, &ED_ERRORS, &ED_ACTIONS] {
        k.with(|m| *m.borrow_mut() = None);
    }
    SLOTS.with(|m| *m.borrow_mut() = None);
    ACCESS.with(|m| *m.borrow_mut() = None);
    REQS.with(|m| *m.borrow_mut() = None);
    REQ_FIELDS.with(|m| *m.borrow_mut() = None);
    ED_NODES.with(|m| *m.borrow_mut() = None);
    ED_PROPS.with(|m| *m.borrow_mut() = None);
    ED_KINDS.with(|m| *m.borrow_mut() = None);
    ED_DATA.with(|m| *m.borrow_mut() = None);
}

type Slot<Row> = RefCell<Option<ModelId<Row>>>;

/// The model a list is shown from, made once and given the rows when they changed.
fn keep<Row: Clone + PartialEq + 'static>(cx: &mut Cx, slot: &'static LocalKey<Slot<Row>>, rows: Vec<Row>) -> Option<ModelId<Row>> {
    let id = slot.with(|s| *s.borrow());
    match id {
        Some(id) => {
            cx.with_model(id, |m: &mut VecModel<Row>, log| {
                if m.rows() != rows.as_slice() {
                    m.assign(rows, log);
                }
            });
            Some(id)
        }
        None => {
            let id = cx.add_model(VecModel::from_rows(rows));
            slot.with(|s| *s.borrow_mut() = Some(id));
            Some(id)
        }
    }
}

thread_local! {
    static PROPS: Slot<PanelRow> = const { RefCell::new(None) };
    static GLOBALS: Slot<PanelRow> = const { RefCell::new(None) };
    static PICKED: Slot<PanelRow> = const { RefCell::new(None) };
    static LOG: Slot<LogRow> = const { RefCell::new(None) };
    static ERRORS: Slot<LogRow> = const { RefCell::new(None) };
    static SLOTS: Slot<SlotRow> = const { RefCell::new(None) };
    static ACCESS: Slot<AccessRow> = const { RefCell::new(None) };
    static REQS: Slot<ReqRow> = const { RefCell::new(None) };
    static REQ_FIELDS: Slot<ReqFieldRow> = const { RefCell::new(None) };
    static REQ_LOG: Slot<LogRow> = const { RefCell::new(None) };
    static ED_NODES: Slot<EdNodeRow> = const { RefCell::new(None) };
    static ED_PROPS: Slot<EdPropRow> = const { RefCell::new(None) };
    static ED_KINDS: Slot<EdKindRow> = const { RefCell::new(None) };
    static ED_DATA: Slot<EdDataRow> = const { RefCell::new(None) };
    static ED_ERRORS: Slot<LogRow> = const { RefCell::new(None) };
    static ED_ACTIONS: Slot<LogRow> = const { RefCell::new(None) };
}

fn data<R>(f: impl FnOnce(&Data) -> R) -> R {
    DATA.with(|d| f(&d.borrow()))
}

// ---- the lists, read through the panel's `bind`s ----

pub fn properties(cx: &mut Cx) -> Option<ModelId<PanelRow>> {
    keep(cx, &PROPS, data(|d| d.properties.clone()))
}
pub fn globals(cx: &mut Cx) -> Option<ModelId<PanelRow>> {
    keep(cx, &GLOBALS, data(|d| d.globals.clone()))
}
pub fn picked_fields(cx: &mut Cx) -> Option<ModelId<PanelRow>> {
    keep(cx, &PICKED, data(|d| d.picked_fields.clone()))
}
pub fn log_rows(cx: &mut Cx) -> Option<ModelId<LogRow>> {
    keep(cx, &LOG, data(|d| d.log.clone()))
}
pub fn error_rows(cx: &mut Cx) -> Option<ModelId<LogRow>> {
    keep(cx, &ERRORS, data(|d| d.errors.clone()))
}
pub fn slot_rows(cx: &mut Cx) -> Option<ModelId<SlotRow>> {
    keep(cx, &SLOTS, data(|d| d.slots.clone()))
}
pub fn access_rows(cx: &mut Cx) -> Option<ModelId<AccessRow>> {
    keep(cx, &ACCESS, data(|d| d.access.clone()))
}
pub fn request_rows(cx: &mut Cx) -> Option<ModelId<ReqRow>> {
    let picked = page(|p| p.picked);
    let rows = sendable().iter().enumerate().map(|(i, d)| ReqRow { id: d.id.to_string(), picked: i as i32 == picked }).collect();
    keep(cx, &REQS, rows)
}
pub fn request_field_rows(cx: &mut Cx) -> Option<ModelId<ReqFieldRow>> {
    let rows = match picked_desc() {
        None => Vec::new(),
        Some(d) => {
            let vals = page(|p| p.values.get(d.id).cloned().unwrap_or_default());
            d.fields
                .iter()
                .map(|f| {
                    let mut info = format!("{} {}", place_word(f.place), rq::field_type_name(f.ty));
                    if f.required {
                        info.push_str(", required");
                    } else if f.omit {
                        info.push_str(", or nothing");
                    }
                    let value = vals.iter().find(|(n, _)| n == f.name).map(|(_, v)| v.clone()).unwrap_or_default();
                    ReqFieldRow { name: f.name.to_string(), info, hint: f.def.unwrap_or("").to_string(), value }
                })
                .collect()
        }
    };
    keep(cx, &REQ_FIELDS, rows)
}
pub fn request_log_rows(cx: &mut Cx) -> Option<ModelId<LogRow>> {
    let rows = REQ_LINES.lock().unwrap_or_else(|p| p.into_inner()).iter().map(|t| LogRow { text: t.clone() }).collect();
    keep(cx, &REQ_LOG, rows)
}
pub fn editor_nodes(cx: &mut Cx) -> Option<ModelId<EdNodeRow>> {
    let rows = crate::layout_editor::node_rows().into_iter().map(|(depth, label, selected)| EdNodeRow { depth, label, selected }).collect();
    keep(cx, &ED_NODES, rows)
}
pub fn editor_props(cx: &mut Cx) -> Option<ModelId<EdPropRow>> {
    let rows = crate::layout_editor::prop_rows().into_iter().map(|(name, kind, value, hint, set)| EdPropRow { name, kind, value, hint, set }).collect();
    keep(cx, &ED_PROPS, rows)
}
pub fn editor_kinds(cx: &mut Cx) -> Option<ModelId<EdKindRow>> {
    let armed = crate::layout_editor::with(|e| if e.on { Some(e.armed.clone()) } else { None });
    let rows = match armed {
        None => Vec::new(),
        Some(armed) => rdil_ui::dynamic::kinds().into_iter().filter(|k| k.make.is_some()).map(|k| EdKindRow { name: k.name.to_string(), container: k.container, armed: armed == k.name }).collect(),
    };
    keep(cx, &ED_KINDS, rows)
}
pub fn editor_data(cx: &mut Cx) -> Option<ModelId<EdDataRow>> {
    let rows = crate::layout_editor::with(|e| if e.on { e.data.members().iter().map(|(k, v)| EdDataRow { key: k.clone(), value: v.dump() }).collect() } else { Vec::new() });
    keep(cx, &ED_DATA, rows)
}
pub fn editor_errors(cx: &mut Cx) -> Option<ModelId<LogRow>> {
    let rows = crate::layout_editor::with(|e| if e.on { e.report.errors.iter().map(|t| LogRow { text: t.clone() }).collect() } else { Vec::new() });
    keep(cx, &ED_ERRORS, rows)
}
pub fn editor_actions(cx: &mut Cx) -> Option<ModelId<LogRow>> {
    let rows = crate::layout_editor::with(|e| e.actions.iter().map(|t| LogRow { text: t.clone() }).collect());
    keep(cx, &ED_ACTIONS, rows)
}

// ---- edits ----

pub fn set_property(name: String, value: String) {
    push(Cmd::SetProperty(name, value));
}
pub fn set_global(name: String, value: String) {
    push(Cmd::SetGlobal(name, value));
}
pub fn set_picked_field(name: String, value: String) {
    push(Cmd::SetPickedField(name, value));
}

// ---- buttons ----

pub fn prev_component() {
    push(Cmd::PrevComponent);
}
pub fn next_component() {
    push(Cmd::NextComponent);
}
pub fn prev_preset() {
    push(Cmd::PrevPreset);
}
pub fn next_preset() {
    push(Cmd::NextPreset);
}
pub fn toggle_landscape() {
    push(Cmd::ToggleLandscape);
}
pub fn zoom_out() {
    push(Cmd::ZoomOut);
}
pub fn zoom_in() {
    push(Cmd::ZoomIn);
}
pub fn zoom_fit() {
    push(Cmd::ZoomFit);
}
pub fn zoom_1to1() {
    push(Cmd::Zoom1to1);
}
pub fn pull_font() {
    push(Cmd::PullFont);
}
pub fn clear_log() {
    push(Cmd::ClearLog);
}
pub fn clear_errors() {
    push(Cmd::ClearErrors);
}
pub fn toggle_inspect() {
    push(Cmd::ToggleInspect);
}
pub fn toggle_follow() {
    push(Cmd::ToggleFollow);
}
pub fn toggle_watch() {
    push(Cmd::ToggleWatch);
}
pub fn reload_now() {
    push(Cmd::ReloadNow);
}
pub fn screenshot() {
    push(Cmd::Screenshot);
}

// ---- the network and the requests (R14a; DIL's dil_preview.cpp) ----

use rdil_net::req as rq;
use rdil_net::status::{Reachability, Transport};

pub fn net_real() {
    push(Cmd::SimulateNet(None));
}
pub fn net_offline() {
    push(Cmd::SimulateNet(Some(Reachability { online: false, transport: Transport::None, ..Default::default() })));
}
pub fn net_wifi() {
    push(Cmd::SimulateNet(Some(Reachability { online: true, transport: Transport::Wifi, ..Default::default() })));
}
pub fn net_cellular() {
    push(Cmd::SimulateNet(Some(Reachability { online: true, metered: true, transport: Transport::Cellular, ..Default::default() })));
}

/// What the requests' page holds: the block picked, what was typed per request id and
/// field (an empty field is not set: the declaration's default applies), and the last
/// answer.
#[derive(Default)]
pub struct RequestPage {
    pub picked: i32,
    pub values: std::collections::HashMap<&'static str, Vec<(String, String)>>,
    pub handle: rdil_net::Handle,
    pub busy: bool,
    pub result: String,
    pub headers: String,
    pub body: String,
}

thread_local! {
    static PAGE: RefCell<RequestPage> = RefCell::new(RequestPage::default());
}

pub fn page<R>(f: impl FnOnce(&mut RequestPage) -> R) -> R {
    PAGE.with(|p| f(&mut p.borrow_mut()))
}

/// debug.dil.req's lines, newest first (at most 200): written from rdil-net's workers too.
static REQ_LINES: std::sync::Mutex<std::collections::VecDeque<String>> = std::sync::Mutex::new(std::collections::VecDeque::new());

fn req_log_sink(line: &str) {
    let mut l = REQ_LINES.lock().unwrap_or_else(|p| p.into_inner());
    l.push_front(line.to_string());
    l.truncate(200);
}

/// The log is caught from the start, so the screen's first requests are in it too.
pub fn hook_request_log() {
    rq::set_log_sink(Some(req_log_sink));
}

/// The blocks that can be sent (one with no url of its own is only ever reused).
pub fn sendable() -> Vec<&'static rq::RequestDesc> {
    (0..rq::request_count()).filter_map(rq::request_at).filter(|d| !d.url.is_empty()).collect()
}

pub fn picked_desc() -> Option<&'static rq::RequestDesc> {
    let all = sendable();
    if all.is_empty() {
        return None;
    }
    let i = page(|p| {
        if p.picked < 0 || p.picked as usize >= all.len() {
            p.picked = 0;
        }
        p.picked as usize
    });
    Some(all[i])
}

fn place_word(p: rq::Place) -> &'static str {
    match p {
        rq::Place::Header => "header",
        rq::Place::Query => "get",
        rq::Place::Post => "post",
        rq::Place::Interp => "param",
    }
}

pub fn request_count() -> i32 {
    sendable().len() as i32
}

/// "GET https://.../users  (ListUsers, api.req:31)"
pub fn request_line() -> String {
    let Some(d) = picked_desc() else { return String::new() };
    let file = d.file.rsplit(['/', '\\']).next().unwrap_or(d.file);
    format!("{} {}{}  ({}, {}:{})", d.method.name(), d.base, d.url, d.name, file, d.line)
}

pub fn request_log_count() -> i32 {
    REQ_LINES.lock().unwrap_or_else(|p| p.into_inner()).len() as i32
}

pub fn pick_request(i: i32) {
    if i >= 0 && (i as usize) < sendable().len() {
        page(|p| p.picked = i);
    }
}

pub fn set_request_field(name: String, value: String) {
    let Some(d) = picked_desc() else { return };
    page(|p| {
        let vals = p.values.entry(d.id).or_default();
        match vals.iter_mut().find(|(n, _)| *n == name) {
            Some(v) => v.1 = value,
            None => vals.push((name, value)),
        }
    });
}

pub fn send_request() {
    push(Cmd::SendRequest);
}

pub fn cancel_request() {
    push(Cmd::CancelRequest);
}

pub fn clear_request_log() {
    REQ_LINES.lock().unwrap_or_else(|p| p.into_inner()).clear();
}

/// The picked block, sent the id-keyed way (the world runs it, with the frame's Cx).
pub fn run_send(cx: &mut Cx) {
    let Some(d) = picked_desc() else { return };
    page(|p| p.handle.cancel());
    let mut prepared = rq::prepare_request(d.id);
    for (n, v) in page(|p| p.values.get(d.id).cloned().unwrap_or_default()) {
        if v.is_empty() {
            continue;
        }
        if d.fields.iter().any(|f| f.name == n && f.place == rq::Place::Header) {
            prepared.set_header(&n, &v);
        } else {
            prepared.set_param(&n, &v);
        }
    }
    page(|p| {
        p.busy = true;
        p.result = "sending...".into();
        p.headers.clear();
        p.body.clear();
    });
    let h = rq::make_prepared(cx, &prepared, |_, r| {
        page(|p| {
            p.busy = false;
            p.result = format!("{}  -- {} ms, {} bytes", r.summary(), r.total_ms, r.received);
            p.headers = r.headers.iter().map(|h| format!("{}: {}", h.name, h.value)).collect::<Vec<_>>().join("\n");
            let body = String::from_utf8_lossy(&r.body);
            p.body = if r.body.len() > 4096 { format!("{}\n... ({} bytes in all)", String::from_utf8_lossy(&r.body[..4096]), r.body.len()) } else { body.into_owned() };
        });
    });
    page(|p| p.handle = h);
}

pub fn run_cancel() {
    page(|p| {
        p.handle.cancel();
        if p.busy {
            p.busy = false;
            p.result = "cancelled".into();
        }
    });
}

// ---- the layout editor (--edit-layout; an app with the dynamic module) ----

use crate::layout_editor as le;

pub fn editor_select(row: i32) {
    le::select(row);
}
pub fn editor_set_prop(name: String, value: String) {
    le::set_prop(&name, &value);
}
pub fn editor_set_id(id: String) {
    le::set_id(&id);
}
pub fn editor_arm(kind: String) {
    le::with(|e| e.armed = kind);
}
pub fn editor_add(kind: String) {
    le::add(&kind);
}
pub fn editor_delete() {
    le::delete();
}
pub fn editor_up() {
    le::shift(-1);
}
pub fn editor_down() {
    le::shift(1);
}
pub fn editor_indent() {
    le::indent();
}
pub fn editor_outdent() {
    le::outdent();
}
pub fn editor_undo() {
    le::undo();
}
pub fn editor_redo() {
    le::redo();
}
pub fn editor_save() {
    le::save();
}
pub fn editor_sign() {
    le::sign();
}
pub fn editor_set_key_path(path: String) {
    le::with(|e| e.key_file = path);
}
pub fn editor_toggle_interact() {
    le::toggle_interact();
}
pub fn editor_set_data(key: String, value: String) {
    le::set_data(&key, &value);
}
