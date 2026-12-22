//! rdil-alarm on Linux (DIL's dil_alarm_linux.cpp): as on Windows, an alarm is a record in
//! <files>/dil_alarm/<id>.txt and something that starts the program with `--dil-alarm <id>`
//! at its time -- here a systemd user timer (rdil-dbus's systemd.rs), which does not wake a
//! sleeping machine. That launch puts the alarm's notification up (critical, its buttons
//! heard as ActionInvoked) and hands the alarm to the instance running (rdil-notify's
//! Fire); with none, it is the app, its window hidden until a tap shows it, and it quits
//! when the ring is over.

use crate::{Acted, Alarm, Fired, parse, serialize};
use rdil_dbus::systemd::{self, Start};
use rdil_notify::linux::{self as notify, Out};
use rdil_ui::Cx;

fn app_id() -> String {
    let id = rdil_sys::identity::app_id();
    if id.is_empty() { "app".into() } else { id }
}

fn tag_of(id: i32) -> String {
    format!("alarm {id}")
}

fn records_dir() -> String {
    format!("{}/dil_alarm", rdil_work::files_dir())
}

fn record_path(id: i32) -> String {
    format!("{}/{id}.txt", records_dir())
}

fn load(id: i32) -> Option<Alarm> {
    let mut a = parse(&std::fs::read_to_string(record_path(id)).ok()?)?;
    a.id = id;
    Some(a)
}

fn record_ids() -> Vec<i32> {
    std::fs::read_dir(records_dir()).map(|d| d.flatten().filter_map(|e| e.path().file_stem()?.to_str()?.parse().ok()).filter(|&i: &i32| i != 0).collect()).unwrap_or_default()
}

pub(crate) fn remove_notification(id: i32) {
    notify::close_kind("alarm", id);
}

pub(crate) fn set(a: &Alarm) -> bool {
    if a.id == 0 || a.task.is_empty() {
        rdil_core::log::error("dil.alarm", "set: an id and a task are needed");
        return false;
    }
    let text = serialize(a);
    let path = record_path(a.id);
    if std::fs::read_to_string(&path).is_ok_and(|have| have == text) && systemd::exists(&app_id(), &tag_of(a.id)) {
        return true; // the same alarm again: nothing to redo
    }
    let _ = std::fs::create_dir_all(records_dir());
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, &text).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
        rdil_core::log::error("dil.alarm", &format!("set: cannot write {path}"));
        return false;
    }
    let s = Start { tag: tag_of(a.id), argv: vec![systemd::program(), "--dil-alarm".into(), a.id.to_string(), "--log".into()], at_unix_ms: a.at_unix_ms, period_ms: 0, on_mains: false, persisted: true, description: format!("dil::alarm {} of {}", a.id, app_id()) };
    if let Err(e) = systemd::set(&app_id(), &s) {
        rdil_core::log::error("dil.alarm", &format!("set {}: {e}", a.id));
        let _ = std::fs::remove_file(&path);
        return false;
    }
    rdil_core::log::info("dil.alarm", &format!("set {} at {} ({})", a.id, a.at_unix_ms, a.payload));
    true
}

pub(crate) fn cancel(id: i32) {
    systemd::remove(&app_id(), &tag_of(id));
    let _ = std::fs::remove_file(record_path(id));
    remove_notification(id);
    rdil_core::log::info("dil.alarm", &format!("cancel {id}"));
}

pub(crate) fn cancel_all() {
    for id in record_ids() {
        cancel(id);
    }
}

fn show(a: &Alarm) {
    let actions = a.actions.iter().take(3).map(|x| (x.id.clone(), x.label.clone())).collect();
    let title = if a.title.is_empty() { "Alarm".into() } else { a.title.clone() };
    notify::show_out(Out { id: a.id, kind: "alarm", title, body: a.body.clone(), payload: a.payload.clone(), actions, urgency: 2, silent: true, resident: true, value: None });
}

/// The ring in this process: the hooks told, the task on a thread of its own; when it is
/// over, a launch with no window shown quits.
fn start_in_app(cx: &mut Cx, id: i32) {
    let Some(a) = load(id) else {
        rdil_core::log::error("dil.alarm", &format!("alarm {id}: no record; nothing to ring"));
        remove_notification(id);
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

fn quit_if_hidden(cx: &mut Cx) {
    if rdil_ui::app_window::start_hidden(cx) && !rdil_ui::app_window::shown(cx) {
        rdil_ui::app_window::quit(cx);
    }
}

fn acted(_cx: &mut Cx, id: i32, action: &str, payload: &str) {
    crate::deliver_acted(Acted { id, action: action.into(), payload: payload.into() });
}

pub(crate) fn install(cx: &mut Cx) {
    notify::set_act_hook(Some(acted));
    notify::set_fire_hook(Some(fire_here));
    let args: Vec<String> = std::env::args().collect();
    let Some(id) = args.iter().position(|a| a == "--dil-alarm").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok()).filter(|&i| i != 0) else { return };
    let Some(a) = load(id) else {
        rdil_core::log::info("dil.alarm", &format!("alarm {id}: no record (cancelled meanwhile); nothing to do"));
        std::process::exit(0);
    };
    if notify::hand_to_instance("Fire", id) {
        // the instance shows it too: its notification is its own, so its buttons reach it
        rdil_core::log::info("dil.alarm", &format!("alarm {id}: handed to the running instance"));
        std::process::exit(0);
    }
    rdil_core::log::info("dil.alarm", &format!("alarm {id}: no instance running; this launch rings it"));
    show(&a);
    rdil_ui::app_window::set_start_hidden(cx, true);
    rdil_core::PostHost::posted(cx).post_local(move |cx: &mut Cx| start_in_app(cx, id));
}

/// The instance's ring for a launch's Fire: the notification is put up here, so that its
/// buttons reach this process.
fn fire_here(cx: &mut Cx, id: i32) {
    if let Some(a) = load(id) {
        show(&a);
    }
    start_in_app(cx, id);
}
