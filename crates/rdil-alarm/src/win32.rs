//! rdil-alarm on Windows (DIL's dil_alarm_win32.cpp): an alarm is a record
//! in <files>\dil_alarm\<id>.txt and a Task Scheduler task (rdil-work's register_exec)
//! that wakes the machine and starts the exe with `--dil-alarm <id>`. That launch puts the
//! alarm's toast up (scenario "alarm", its buttons as protocol launches rdil-notify reads
//! back) and hands the alarm to the instance running (WM_COPYDATA 'DILA'); with none, it is
//! the app, its window hidden until a tap shows it, and it quits when the ring is over.

use crate::{Acted, Alarm, Fired, parse, serialize};
use rdil_ui::Cx;

/// What an alarm handed over in WM_COPYDATA is marked with (DIL's kCopyDataFire, 'DILA').
pub const COPYDATA_FIRE: usize = 0x4449_4C41;

const GROUP: &str = "dil.alarm";

fn tag_of(id: i32) -> String {
    format!("alarm {id}")
}

fn records_dir() -> String {
    format!("{}\\dil_alarm", rdil_work::files_dir())
}

fn record_path(id: i32) -> String {
    format!("{}\\{id}.txt", records_dir())
}

fn load(id: i32) -> Option<Alarm> {
    let mut a = parse(&std::fs::read_to_string(record_path(id)).ok()?)?;
    a.id = id;
    Some(a)
}

fn record_ids() -> Vec<i32> {
    std::fs::read_dir(records_dir()).map(|d| d.flatten().filter_map(|e| e.path().file_stem()?.to_str()?.parse().ok()).filter(|&i: &i32| i != 0).collect()).unwrap_or_default()
}

fn toast_xml(a: &Alarm) -> String {
    use rdil_notify::win32::{action_uri, escape_xml, tap_uri};
    let mut x = format!("<toast launch=\"{}\" activationType=\"protocol\" scenario=\"alarm\"><visual><binding template=\"ToastGeneric\">", escape_xml(&tap_uri(a.id, &a.payload)));
    x += &format!("<text>{}</text>", escape_xml(if a.title.is_empty() { "Alarm" } else { &a.title }));
    if !a.body.is_empty() {
        x += &format!("<text>{}</text>", escape_xml(&a.body));
    }
    x += "</binding></visual><audio silent=\"true\"/>";
    if !a.actions.is_empty() {
        x += "<actions>";
        for act in a.actions.iter().take(3) {
            x += &format!("<action content=\"{}\" arguments=\"{}\" activationType=\"protocol\"/>", escape_xml(&act.label), escape_xml(&action_uri(a.id, &act.id, &a.payload)));
        }
        x += "</actions>";
    }
    x += "</toast>";
    x
}

pub(crate) fn remove_toast(id: i32) {
    rdil_notify::win32::remove_toast(&id.to_string(), GROUP);
}

pub(crate) fn set(a: &Alarm) -> bool {
    if a.id == 0 || a.task.is_empty() {
        rdil_core::log::error("dil.alarm", "set: an id and a task are needed");
        return false;
    }
    let text = serialize(a);
    let path = record_path(a.id);
    if std::fs::read_to_string(&path).is_ok_and(|have| have == text) && rdil_work::win32::exec_exists(&tag_of(a.id)) {
        return true; // the same alarm again: nothing to redo
    }
    let _ = std::fs::create_dir_all(records_dir());
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, &text).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
        rdil_core::log::error("dil.alarm", &format!("set: cannot write {path}"));
        return false;
    }
    let app = rdil_host_windows::app_info().map_or("app", |i| i.id);
    if !rdil_work::win32::register_exec(&tag_of(a.id), &format!("--dil-alarm {} --log", a.id), a.at_unix_ms, true, &format!("dil::alarm {} of {app}", a.id)) {
        let _ = std::fs::remove_file(&path);
        return false;
    }
    rdil_core::log::info("dil.alarm", &format!("set {} at {} ({})", a.id, a.at_unix_ms, a.payload));
    true
}

pub(crate) fn cancel(id: i32) {
    rdil_work::win32::delete_exec(&tag_of(id));
    let _ = std::fs::remove_file(record_path(id));
    remove_toast(id);
    rdil_core::log::info("dil.alarm", &format!("cancel {id}"));
}

pub(crate) fn cancel_all() {
    for id in record_ids() {
        cancel(id);
    }
}

/// The ring in this process: the hooks told, the task on a thread of its own; when it is
/// over, a launch with no window shown quits.
fn start_in_app(cx: &mut Cx, id: i32) {
    let Some(a) = load(id) else {
        rdil_core::log::error("dil.alarm", &format!("alarm {id}: no record; nothing to ring"));
        remove_toast(id);
        quit_if_hidden(cx);
        return;
    };
    crate::deliver_fired(Fired { id, payload: a.payload.clone() });
    rdil_core::log::info("dil.alarm", &format!("alarm {id} fell due: task '{}'", a.task));
    let poster = rdil_core::PostHost::posted(cx).poster();
    std::thread::spawn(move || {
        let r = rdil_work::run(&a.task, &a.payload, None);
        rdil_core::log::info("dil.alarm", &format!("alarm {}: task '{}' over ({r:?})", a.id, a.task));
        poster.post(quit_if_hidden);
    });
}

/// A launch with no window for an alarm quits when its ring is over, unless a tap showed
/// the window meanwhile.
fn quit_if_hidden(cx: &mut Cx) {
    if rdil_ui::app_window::start_hidden(cx) && !rdil_ui::app_window::shown(cx) {
        rdil_ui::app_window::quit(cx);
    }
}

/// Task Scheduler's launch: the toast up, and the alarm handed to the instance running.
/// False when there is none: this launch rings it.
fn fire_command(id: i32) -> bool {
    let Some(a) = load(id) else {
        rdil_core::log::info("dil.alarm", &format!("alarm {id}: no record (cancelled meanwhile); nothing to do"));
        return true;
    };
    if !rdil_notify::win32::show_toast_xml(&toast_xml(&a), &id.to_string(), GROUP, false) {
        rdil_core::log::error("dil.alarm", &format!("alarm {id}: the toast could not be shown"));
    }
    if let Some(class) = rdil_host_windows::main_window_class() {
        let first = rdil_sys::win::find_window(&class);
        if !first.is_null() {
            let mut data = id.to_string().into_bytes();
            data.push(0);
            rdil_sys::win::send_copy_data(first, rdil_sys::win::Hwnd::NULL, COPYDATA_FIRE, &data);
            rdil_core::log::info("dil.alarm", &format!("alarm {id}: handed to the running instance"));
            return true;
        }
    }
    rdil_core::log::info("dil.alarm", &format!("alarm {id}: no instance running; this launch rings it"));
    false
}

fn copied_fire(cx: &mut Cx, data: &[u8]) {
    let body = data.strip_suffix(&[0]).unwrap_or(data);
    if let Some(id) = String::from_utf8_lossy(body).trim().parse::<i32>().ok().filter(|&i| i != 0) {
        start_in_app(cx, id);
    }
}

fn acted(cx: &mut Cx, id: i32, action: &str, payload: &str) {
    let _ = cx;
    crate::deliver_acted(Acted { id, action: action.into(), payload: payload.into() });
}

pub(crate) fn install(cx: &mut Cx) {
    rdil_host_windows::add_copydata_hook(COPYDATA_FIRE, copied_fire);
    rdil_notify::win32::set_act_hook(Some(acted));
    let args: Vec<String> = std::env::args().collect();
    let Some(id) = args.iter().position(|a| a == "--dil-alarm").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok()).filter(|&i| i != 0) else { return };
    if fire_command(id) {
        std::process::exit(0);
    }
    // this launch is the app, with no window shown until a tap on the toast asks for one;
    // the ring starts once the screen exists to show it
    rdil_ui::app_window::set_start_hidden(cx, true);
    rdil_core::PostHost::posted(cx).post_local(move |cx: &mut Cx| start_in_app(cx, id));
}

/// Takes the alarms out again (the app's --unregister).
pub fn unregister() {
    cancel_all();
}
