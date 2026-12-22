//! The demo's state and its address books (DIL's app_state.h and contacts.cpp), finished by
//! hand from dil2rdil's conversion: DIL's `dil::Model` subclasses are the context's own row
//! models here (D78), so each function takes the context.

use crate::main_screen::{City, Contact};
use rdil_ui::Cx;
use rdil_ui::model::{AppModelSlot, AppRows, ModelId, app_model};
use std::cell::{Cell, RefCell};

#[derive(Clone, Default)]
pub struct State {
    pub frames: i32,
}

thread_local! {
    pub static STATE: RefCell<State> = RefCell::new(State::default());
}

// ---- the address book behind the models page ----

thread_local! {
    static BOOK: AppModelSlot<Contact> = const { Cell::new(None) };
    /// numbers the contacts `add` makes
    static MADE: Cell<i32> = const { Cell::new(0) };
}

fn person(name: &str, phone: &str, star: bool) -> Contact {
    Contact { name: name.to_string(), phone: phone.to_string(), star }
}

fn seed() -> Vec<Contact> {
    vec![
        person("Ada Lovelace", "+44 20 7946 0101", true),
        person("Alan Turing", "+44 20 7946 0102", false),
        person("Grace Hopper", "+1 202 555 0103", false),
        person("Edsger Dijkstra", "+31 20 555 0104", true),
        person("Barbara Liskov", "+1 617 555 0105", false),
    ]
}

/// Made, and seeded, on first use.
fn book(cx: &mut Cx) -> AppRows<'_, Contact> {
    let first = BOOK.with(|b| b.get().is_none());
    let mut b = app_model(cx, &BOOK);
    if first {
        b.assign(seed());
    }
    b
}

pub fn contacts(cx: &mut Cx) -> Option<ModelId<Contact>> {
    book(cx).id()
}

/// A new contact at the top.
pub fn contacts_add(cx: &mut Cx) {
    let made = MADE.with(|m| {
        m.set(m.get() + 1);
        m.get()
    });
    book(cx).insert(0, person(&format!("New contact {made}"), &format!("+1 555 01{:02}", made % 100), false));
}

/// The second contact goes.
pub fn contacts_remove(cx: &mut Cx) {
    let mut b = book(cx);
    if b.count() < 2 {
        return;
    }
    b.remove(1, 1);
}

/// The third contact's name changes.
pub fn contacts_rename(cx: &mut Cx) {
    let mut b = book(cx);
    if b.count() < 3 {
        return;
    }
    b.edit_row(2, Contact::F_name, |c| {
        // (as the C++: a name holding " (renamed)" loses its last ten bytes)
        c.name = if c.name.contains(" (renamed)") { c.name[..c.name.len() - 10].to_string() } else { format!("{} (renamed)", c.name) };
    });
}

/// The last contact moves to the top.
pub fn contacts_rotate(cx: &mut Cx) {
    let mut b = book(cx);
    if b.count() < 2 {
        return;
    }
    let last = b.count() - 1;
    b.move_rows(last, 0, 1);
}

/// A contact's star is toggled.
pub fn contacts_star(cx: &mut Cx, row: i32) {
    let mut b = book(cx);
    if row < 0 || row >= b.count() {
        return;
    }
    b.edit_row(row, Contact::F_star, |c| c.star = !c.star);
}

/// Back to the first five.
pub fn contacts_reset(cx: &mut Cx) {
    MADE.with(|m| m.set(0));
    book(cx).assign(seed());
}

// ---- 2000 cities ----

thread_local! {
    static ATLAS: AppModelSlot<City> = const { Cell::new(None) };
}

pub fn cities(cx: &mut Cx) -> Option<ModelId<City>> {
    let first = ATLAS.with(|a| a.get().is_none());
    let mut a = app_model(cx, &ATLAS);
    if first {
        let n = 2000;
        a.assign(
            (0..n)
                .map(|i| {
                    let country = i * 26 / n;
                    City { name: format!("City {:04}", i + 1), country: format!("Country {}", (b'A' + country as u8) as char), people: 1000 + (i * 7919) % 90000 }
                })
                .collect(),
        );
    }
    a.id()
}

// ---- the scale page's 10,000 contacts ----

thread_local! {
    static CROWD: AppModelSlot<Contact> = const { Cell::new(None) };
    static INSERTS: Cell<i32> = const { Cell::new(0) };
    static REMOVES: Cell<i32> = const { Cell::new(0) };
    static STEP: Cell<i32> = const { Cell::new(0) };
}

fn crowd_rows() -> Vec<Contact> {
    const FIRST: [&str; 52] = [
        "Ada", "Alan", "Beatrix", "Boris", "Clara", "Cyrus", "Dora", "Dmitri", "Edith", "Emil", "Flora", "Felix", "Greta", "Gustav", "Hilda", "Hugo", "Ines", "Igor", "Joan", "Jonas", "Kira", "Kurt", "Lena", "Lucas", "Mara", "Milo", "Nora", "Nils", "Olga", "Otto", "Paula", "Pavel", "Quinn",
        "Quentin", "Rosa", "Rafael", "Sofia", "Stefan", "Tara", "Tomas", "Uma", "Ulrich", "Vera", "Victor", "Wanda", "Walter", "Xenia", "Xavier", "Yara", "Yusuf", "Zoe", "Zeno",
    ];
    const LAST: [&str; 26] = [
        "Abbott", "Barros", "Castell", "Dunmore", "Eriksen", "Fontaine", "Garrido", "Holm", "Iversen", "Jansen", "Kowalski", "Lindqvist", "Moreau", "Novak", "Okafor", "Petrov", "Quiroga", "Rossi", "Sato", "Tanaka", "Ueda", "Vargas", "Weber", "Xu", "Yilmaz", "Zapata",
    ];
    let mut seed: u32 = 20260917;
    let mut rnd = |n: u32| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) % n) as usize
    };
    let mut rows: Vec<Contact> = (0..10000)
        .map(|_| {
            // (the C++ draws these inside snprintf's arguments, whose order C++ leaves to the
            // compiler: clang, which builds DIL for Android, goes left to right, MSVC often
            // the other way. rdil takes them left to right, written out.)
            let first = FIRST[rnd(FIRST.len() as u32)];
            let initial = (b'A' + rnd(26) as u8) as char;
            let last = LAST[rnd(LAST.len() as u32)];
            let (a, b) = (rnd(1000), rnd(10000));
            let star = rnd(9) == 0;
            Contact { name: format!("{first} {initial}. {last}"), phone: format!("+1 555 {a:03} {b:04}"), star }
        })
        .collect();
    rows.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    rows
}

fn crowd(cx: &mut Cx) -> AppRows<'_, Contact> {
    let first = CROWD.with(|c| c.get().is_none());
    let mut c = app_model(cx, &CROWD);
    if first {
        c.assign(crowd_rows());
    }
    c
}

pub fn scale_contacts(cx: &mut Cx) -> Option<ModelId<Contact>> {
    crowd(cx).id()
}

pub fn scale_insert(cx: &mut Cx, row: i32) {
    let mut c = crowd(cx);
    if c.count() == 0 {
        return;
    }
    let row = row.clamp(0, c.count() - 1);
    let Some(mut n) = c.row(row).cloned() else { return };
    n.name += " +"; // sorts right after the row it copies
    n.star = !n.star;
    c.insert(row + 1, n);
    INSERTS.with(|i| i.set(i.get() + 1));
}

pub fn scale_remove(cx: &mut Cx, row: i32) {
    let mut c = crowd(cx);
    if c.count() <= 1 {
        return;
    }
    let row = row.clamp(0, c.count() - 1);
    c.remove(row, 1);
    REMOVES.with(|r| r.set(r.get() + 1));
}

/// Insert, remove, insert three, remove three: the count stays near 10,000.
pub fn scale_step(cx: &mut Cx, row: i32) {
    let phase = STEP.with(|s| {
        let p = s.get() % 4;
        s.set(s.get() + 1);
        p
    });
    let times = if phase < 2 { 1 } else { 3 };
    for _ in 0..times {
        if phase % 2 == 0 {
            scale_insert(cx, row);
        } else {
            scale_remove(cx, row);
        }
    }
}

// ---- what the device checks log (Android's log only, as DIL's) ----

#[cfg(target_os = "android")]
fn device_log(tag: &str, line: &str) {
    rdil_core::log::info(tag, line);
}

#[cfg(not(target_os = "android"))]
fn device_log(_tag: &str, _line: &str) {}

/// DIL logs the native heap too (mallinfo); rdil has no such count to log.
pub fn scale_counted(live: i32, pooled: i32, dying: i32, labels: i32, rows: i32, top_px: i32, stress: bool) {
    let (inserts, removes) = (INSERTS.with(Cell::get), REMOVES.with(Cell::get));
    device_log("dilscale", &format!("live {live} pooled {pooled} dying {dying} labels {labels} rows {rows} top {top_px} stress {} inserts {inserts} removes {removes}", stress as i32));
}

#[allow(clippy::too_many_arguments)]
pub fn stage5_counted(current: i32, offset100: i32, cards: i32, cells: i32, pooled: i32, top_row: i32, key: &str, up: bool, first: &str) {
    device_log("dilstage5", &format!("current {current} offset {offset100} cards {cards} cells {cells} pooled {pooled} top {top_row} key {key} up {} first {first}", up as i32));
}

pub fn views_counted(live: i32, pooled: i32, labels: i32, top_dp: i32, section: &str) {
    device_log("dilviews", &format!("live {live} pooled {pooled} labels {labels} top {top_dp} section {section}"));
}

pub fn notes_counted(shown: i32, made: i64, dropped: i64, allocated: i64) {
    device_log("dilnotes", &format!("shown {shown} live {} made {made} dropped {dropped} allocated {allocated}", made - dropped));
}

// ---- what the device checks read of a list (DIL's ListView accessors) ----

pub struct ListCounts {
    pub live: i32,
    pub pooled: i32,
    pub dying: i32,
    pub sections: i32,
    pub rows: i32,
    pub content_y: f32,
}

pub fn list_counts(cx: &mut Cx, id: rdil_ui::ItemId) -> ListCounts {
    let tree = &cx.tree;
    let content_y = tree.flickable(id).map_or(0.0, |f| f.content_y());
    match tree.list_view(id) {
        Some(v) => ListCounts { live: v.live_count(), pooled: v.pooled_count(), dying: v.dying_count(), sections: v.section_count(), rows: v.count(), content_y },
        None => ListCounts { live: 0, pooled: 0, dying: 0, sections: 0, rows: 0, content_y },
    }
}

/// The row at (`x`, the view's top + `y_in_view`), in the content's px (DIL's
/// `index_at(x, content_y() + y)`).
pub fn list_index_at(cx: &mut Cx, id: rdil_ui::ItemId, x: f32, y_in_view: f32) -> i32 {
    let top = cx.tree.flickable(id).map_or(0.0, |f| f.content_y());
    cx.tree.list_index_at(id, x, top + y_in_view)
}

/// The row in the middle of the view: where the scale page inserts and removes.
pub fn middle_row(cx: &mut Cx, id: rdil_ui::ItemId) -> i32 {
    let h = cx.tree.flickable(id).map_or(0.0, |f| f.viewport().h);
    list_index_at(cx, id, 1.0, h * 0.5)
}
