//! The C++ namespace `app` of dashboardsample, converted by dil2rdil (D77): what it could not
//! translate is `rdil::todo_cxx!` with the C++ above it, and dil2rdil-report.md lists it.

#![allow(dead_code, unused_imports, unused_parens, unused_assignments, non_snake_case, non_upper_case_globals, clippy::all)]

// (finished by hand: the store is rdil_ui::dynamic::store(), borrowed for each step)

use rdil_json::Value;

/// C++: `app::person`
pub fn person(name: &str, role: &str, tasks: i32) -> Value {
    let mut p = rdil_json::object();
    p.set("name", name.into());
    p.set("role", role.into());
    p.set("tasks", tasks.into());
    p
}

thread_local! {
    static SEED: std::cell::Cell<u32> = const { std::cell::Cell::new(12345) };
}

/// C++: `app::roll`: the same pseudo-random numbers as DIL's, so the two dashboards move
/// alike.
pub fn roll(n: i32) -> i32 {
    let s = SEED.with(|c| {
        let s = c.get().wrapping_mul(1103515245).wrapping_add(12345);
        c.set(s);
        s
    });
    ((s >> 16) % n as u32) as i32
}

pub fn money(cents: i32) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// What every document can read from the start.
pub fn start() {
    let store = rdil_ui::dynamic::store();
    let mut s = store.borrow_mut();
    s.set("visitors", 1204.into());
    s.set("orders", 87.into());
    s.set("revenue", money(912345).into());
    s.set("uptime", "99.98%".into());
    s.set("accent", "#3366ff".into());
    s.set("updated", "just now".into());
    let people = s.list("people");
    if people.count() == 0 {
        people.append(person("Ada", "Engineering", 4));
        people.append(person("Grace", "Compilers", 7));
        people.append(person("Edsger", "Algorithms", 2));
    }
}

/// A second of a live dashboard: one set per key, which reaches only the nodes that read
/// it.
pub fn tick(n: i32) {
    let store = rdil_ui::dynamic::store();
    let mut s = store.borrow_mut();
    let v = s.get("visitors").to_int(0) as i32 + roll(9);
    s.set("visitors", v.into());
    if roll(3) == 0 {
        let o = s.get("orders").to_int(0) as i32 + 1;
        s.set("orders", o.into());
    }
    s.set("revenue", money(912345 + n * 731 + roll(500)).into());
    s.set("updated", format!("{n} s ago").into());
    // A row changing in place: the repeat re-reads only that copy.
    let people = s.list("people");
    if people.count() > 0 {
        let i = roll(people.count());
        let mut p = people.row(i);
        let t = p["tasks"].to_int(0) as i32 + 1;
        p.set("tasks", t.into());
        people.set(i, p);
    }
}

pub fn add_person() {
    const NAMES: [&str; 6] = ["Barbara", "Donald", "Frances", "John", "Katherine", "Niklaus"];
    let store = rdil_ui::dynamic::store();
    let mut s = store.borrow_mut();
    let people = s.list("people");
    let name = NAMES[(people.count() % 6) as usize];
    people.append(person(name, "New", 0));
}

pub fn remove_person() {
    let store = rdil_ui::dynamic::store();
    let mut s = store.borrow_mut();
    let people = s.list("people");
    if people.count() > 0 {
        let last = people.count() - 1;
        people.remove(last, 1);
    }
}

pub fn set_accent(c: &str) {
    rdil_ui::dynamic::store().borrow_mut().set("accent", c.into());
}

/// The budget, measured where it matters: a 1,000-node document (a Column of 333
/// Row > Rectangle + Text cards) parsed and built, best of 10. What the screen's log and
/// logcat show at start.
pub fn measure_build() -> String {
    let mut doc = String::from("{\"type\":\"Column\",\"spacing\":4,\"children\":[");
    for i in 0..333 {
        doc.push_str(&format!("{}{{\"type\":\"Row\",\"spacing\":8,\"children\":[{{\"type\":\"Rectangle\",\"width\":24,\"height\":24,\"radius\":4,\"color\":\"#3366ff\"}},{{\"type\":\"Text\",\"text\":\"Card {i}\",\"font\":{{\"pixelSize\":16}}}}]}}", if i > 0 { "," } else { "" }));
    }
    doc.push_str("]}");
    let mut best = 1e9f64;
    let mut nodes = 0;
    for _ in 0..10 {
        let t0 = std::time::Instant::now();
        let mut rep = rdil_ui::dynamic::BuildReport::default();
        let t = rdil_ui::dynamic::build(doc.as_bytes(), &mut rep, None, &rdil_ui::dynamic::BuildLimits::default());
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        nodes = t.as_ref().map_or(0, |t| t.size());
        best = best.min(ms);
    }
    let b = format!("build: {nodes} nodes in {best:.2} ms ({:.2} us/node), best of 10", if nodes > 0 { best * 1000.0 / nodes as f64 } else { 0.0 });
    rdil_core::log::info("dashboard", &b);
    b
}
