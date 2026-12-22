//! rdil-alarm on the Mac (DIL's dil_alarm_macos.mm): as on Windows and Linux, an alarm is
//! a record in <files>/dil_alarm/<id>.txt and something that starts the program with
//! `--dil-alarm <id>` at its time -- here a LaunchAgent (rdil-work's register_exec over
//! rdil-sys's launchd.rs), which runs a missed one when the Mac wakes but does not wake it.
//! That launch hands the alarm to the instance running (rdil-sys's instance port, message
//! FIRE); with none, it is the app, its window hidden until a tap shows it, its
//! notification (time-sensitive, with the alarm's buttons) its own, and it quits when the
//! ring is over.

use crate::{Acted, Alarm, Fired, parse, serialize};
use rdil_sys::macos::{instance, launchd, usernotify};
use rdil_ui::Cx;
use std::sync::Mutex;

/// The instance port's message: an alarm to ring, its id in decimal.
const FIRE: i32 = 1;

static POSTER: Mutex<Option<rdil_core::Poster<Cx>>> = Mutex::new(None);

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

pub(crate) fn available() -> bool {
    launchd::available()
}

pub(crate) fn remove_notification(id: i32) {
    if usernotify::available() {
        usernotify::remove_alarm(id);
    }
}

pub(crate) fn set(a: &Alarm) -> bool {
    if a.id == 0 || a.task.is_empty() {
        rdil_core::log::error("dil.alarm", "set: an id and a task are needed");
        return false;
    }
    let text = serialize(a);
    let path = record_path(a.id);
    if std::fs::read_to_string(&path).is_ok_and(|have| have == text) && rdil_work::macos::exec_exists(&tag_of(a.id)) {
        return true; // the same alarm again: nothing to redo
    }
    let _ = std::fs::create_dir_all(records_dir());
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, &text).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
        rdil_core::log::error("dil.alarm", &format!("set: cannot write {path}"));
        return false;
    }
    if !rdil_work::macos::register_exec(&tag_of(a.id), &["--dil-alarm".into(), a.id.to_string(), "--log".into()], a.at_unix_ms, true) {
        let _ = std::fs::remove_file(&path);
        return false;
    }
    rdil_core::log::info("dil.alarm", &format!("set {} at {} ({})", a.id, a.at_unix_ms, a.payload));
    true
}

pub(crate) fn cancel(id: i32) {
    rdil_work::macos::delete_exec(&tag_of(id));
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
    if !usernotify::available() {
        return; // a bare executable (a test's) has no notification centre
    }
    let actions: Vec<(String, String)> = a.actions.iter().take(3).map(|x| (x.id.clone(), x.label.clone())).collect();
    usernotify::post_alarm(a.id, if a.title.is_empty() { "Alarm" } else { &a.title }, &a.body, &a.payload, &actions);
}

/// The ring in this process: the hooks told, the task on a thread of its own; when it is
/// over, a launch with no window shown quits. Its agent goes first: a one-shot's calendar
/// would match again a year on.
fn start_in_app(cx: &mut Cx, id: i32) {
    rdil_work::macos::delete_exec(&tag_of(id));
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

/// Another launch handed an alarm over (main thread): its notification put up here, so its
/// buttons reach this process, and rung.
fn on_message(msgid: i32, data: Vec<u8>) {
    let Some(id) = (msgid == FIRE).then(|| String::from_utf8_lossy(&data).parse::<i32>().ok()).flatten() else { return };
    if let Some(p) = POSTER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        p.post(move |cx: &mut Cx| {
            if let Some(a) = load(id) {
                show(&a);
            }
            start_in_app(cx, id);
        });
    }
}

fn acted(id: i32, action: String, payload: String) {
    crate::deliver_acted(Acted { id, action, payload });
}

pub(crate) fn install(cx: &mut Cx) {
    *POSTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(rdil_core::PostHost::posted(cx).poster());
    if usernotify::available() {
        usernotify::set_act_hook(Some(acted));
    }
    let args: Vec<String> = std::env::args().collect();
    let id = args.iter().position(|a| a == "--dil-alarm").and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok()).filter(|&i| i != 0);
    let Some(id) = id else {
        // the instance: answers a launch's hand-over from the start
        if !instance::serve(&app_id(), on_message) {
            rdil_core::log::info("dil.alarm", "another process answers as this app's instance: a launch hands nothing to this one");
        }
        return;
    };
    launchd::leave_job();
    let Some(a) = load(id) else {
        rdil_core::log::info("dil.alarm", &format!("alarm {id}: no record (cancelled meanwhile); nothing to do"));
        rdil_work::macos::delete_exec(&tag_of(id));
        std::process::exit(0);
    };
    if instance::send(&app_id(), FIRE, id.to_string().as_bytes()) {
        rdil_core::log::info("dil.alarm", &format!("alarm {id}: handed to the running instance"));
        std::process::exit(0);
    }
    rdil_core::log::info("dil.alarm", &format!("alarm {id}: no instance running; this launch rings it"));
    instance::serve(&app_id(), on_message);
    show(&a);
    rdil_ui::app_window::set_start_hidden(cx, true);
    rdil_core::PostHost::posted(cx).post_local(move |cx: &mut Cx| start_in_app(cx, id));
}
