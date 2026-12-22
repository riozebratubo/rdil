//! DIL's tests/runtime-dyn/dyn_dtest.cpp, the primitives' half: the registry, trees built
//! from Rust by name, documents, the store, repeats and Host -- dyn_screen.dil driven
//! through rdil-test's Screen.
//!
//! Where rdil differs (D74): a tree's items are made when a Host shows it, and the store is
//! followed at the top of the frame, so a store write shows after a frame rather than at
//! once. A DYNAMIC component (DIL's `--dyn Button`) comes with the components' half.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-runtime-dyn/dyn_test

use rdil_json::Value as Json;
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::*;
use rdil_test_runtime_dyn::dyn_screen::DynScreen;
use rdil_ui::ItemId;
use rdil_ui::dynamic::{self as dyn_, BuildLimits, BuildReport, Store, Tree, VType, Value};
use std::cell::RefCell;
use std::rc::Rc;

type Scr = Screen<DynScreen>;

fn scale() -> f32 {
    ScreenOptions::default().scale
}

fn screen() -> Scr {
    let mut s = Scr::new();
    s.frames(2);
    s
}

/// The test's first tree: the twin of dyn_screen.dil's `twin` Column.
fn first_tree() -> Tree {
    let mut t = Tree::new(None);
    let col = t.add("Column", -1).expect("a Column");
    let bx = t.add("Rectangle", col as i32).expect("a Rectangle");
    t.set(bx, "width", &Value::real(200.0)).expect("width");
    t.set(bx, "height", &Value::real(50.0)).expect("height");
    t.set(bx, "color", &Value::color_of(rdil_ui::Color::rgba(0x33, 0x66, 0xff, 0xff))).expect("color");
    t.set(bx, "radius", &Value::real(8.0)).expect("radius");
    let txt = t.add("Text", col as i32).expect("a Text");
    t.set(txt, "text", &Value::string("hello")).expect("text");
    t.set(txt, "font.pixelSize", &Value::real(20.0)).expect("font.pixelSize");
    t
}

fn show(s: &mut Scr, t: Option<Tree>) {
    let h = s.host();
    s.cx().tree.set_host_content(h, t);
}

fn frame(s: &mut Scr, it: ItemId) -> rdil_ui::Rect {
    s.cx().tree.frame(it)
}

/// The shown tree's node by id, and its item.
fn node_item(s: &mut Scr, id: &str) -> ItemId {
    let h = s.host();
    let t = s.cx().tree.host(h).content().expect("content");
    t.item(t.find(id).expect("the node")).expect("shown")
}

fn content_item(s: &mut Scr, node: usize) -> ItemId {
    let h = s.host();
    s.cx().tree.host(h).content().and_then(|t| t.item(node)).expect("shown")
}

fn text(s: &mut Scr, it: ItemId) -> String {
    s.cx().tree.text(it).map(|t| t.text.clone()).unwrap_or_default()
}

fn store() -> Rc<RefCell<Store>> {
    Rc::new(RefCell::new(Store::default()))
}

fn row(field: &str, v: Json) -> Json {
    let mut r = Json::Object(Default::default());
    r.set(field, v);
    r
}

rdil_test!(Dyn, the_registry_names_primitives_and_their_properties, {
    let rect = dyn_::find_kind("Rectangle");
    verify!(rect.is_some());
    let Some(rect) = rect else { return };
    verify!(rect.container);
    verify!(dyn_::find_prop(rect, "color").is_some());
    verify!(dyn_::find_prop(rect, "width").is_some()); // Item's, through the common base
    verify!(dyn_::find_prop(rect, "visible").is_some());
    verify!(dyn_::find_prop(rect, "colour").is_none());
    let text_k = dyn_::find_kind("Text");
    verify!(text_k.is_some_and(|k| !k.container));
    let wrap = text_k.and_then(|k| dyn_::find_prop(k, "wrapMode"));
    verify!(wrap.is_some_and(|w| w.ty == VType::Enum && w.enum_names.len() > 1));
    verify!(dyn_::find_kind("Slider").is_none()); // not opted in

    let mut t = Tree::new(None);
    let e = t.add("Nonsense", -1).err().unwrap_or_default();
    verify2!(e.contains("Nonsense"), e);
    let r = t.add("Text", -1).expect("a Text");
    verify!(t.add("Text", r as i32).is_err()); // a Text holds nothing
    verify!(t.set(r, "text", &Value::real(3.0)).is_err()); // wrong type
    verify!(t.set(r, "wrapMode", &Value::enumerated("Sideways")).is_err());
    verify!(t.set(r, "wrapMode", &Value::enumerated("WordWrap")).is_ok());
});

rdil_test!(Dyn, an_int_property_holds_numbers_past_an_int, {
    let col = dyn_::find_kind("Text").and_then(|k| dyn_::find_prop(k, "Layout.column"));
    verify!(col.is_some_and(|c| c.ty == VType::Int));
    let Some(col) = col else { return };
    let doc = rdil_json::parse("[3000000000, -3000000000, 1e300]").expect("json");
    compare!(dyn_::convert(doc.at(0), col).map(|v| v.num), Ok(i32::MAX as f64));
    compare!(dyn_::convert(doc.at(1), col).map(|v| v.num), Ok(i32::MIN as f64));
    compare!(dyn_::convert(doc.at(2), col).map(|v| v.num), Ok(i32::MAX as f64));
    // a real past an int, written at a scale as showing it does
    let mut s = screen();
    let mut t = Tree::new(None);
    let r = t.add("Text", -1).expect("a Text");
    verify!(t.set(r, "Layout.column", &Value::real(1e300)).is_ok());
    show(&mut s, Some(t));
    s.frames(1);
    let it = content_item(&mut s, 0);
    compare!(s.cx().tree.layout(it).column, i32::MAX);
});

rdil_test!(Dyn, a_built_tree_measures_as_its_compiled_twin, {
    let mut s = screen();
    let below = s.below();
    let below_before = frame(&mut s, below).y;
    show(&mut s, Some(first_tree()));
    s.frames(1); // the screen around the Host re-lays out in the same frame
    let (tw, ho, tbx) = (s.twin(), s.host(), s.twin_box());
    let (twin, host) = (frame(&mut s, tw), frame(&mut s, ho));
    compare!(host.h.round() as i32, twin.h.round() as i32);
    verify2!(twin.h > 50.0 * scale(), twin.h.to_string());
    compare!((frame(&mut s, below).y - below_before).round() as i32, twin.h.round() as i32);
    // the box inside is where and as big as the twin's
    let bx = content_item(&mut s, 1);
    let (b, tb) = (frame(&mut s, bx), frame(&mut s, tbx));
    compare!(b.w.round() as i32, tb.w.round() as i32);
    compare!(b.h.round() as i32, tb.h.round() as i32);
    compare!((b.y - host.y).round() as i32, (tb.y - twin.y).round() as i32);
});

rdil_test!(Dyn, content_swaps_and_the_screen_follows, {
    let mut s = screen();
    show(&mut s, Some(first_tree()));
    s.frames(1);
    let (above, below) = (s.above(), s.below());
    let with_first = frame(&mut s, below).y;
    let mut t = Tree::new(None);
    let r = t.add("Rectangle", -1).expect("a Rectangle");
    t.set(r, "width", &Value::real(100.0)).expect("width");
    t.set(r, "height", &Value::real(300.0)).expect("height");
    let h = s.host();
    let rev = s.cx().tree.host(h).revision();
    show(&mut s, Some(t));
    verify!(s.cx().tree.host(h).revision() != rev);
    s.frames(1);
    let gap = |s: &mut Scr| {
        let (a, b) = (frame(s, above), frame(s, below));
        (b.y - (a.y + a.h)).round() as i32
    };
    compare!(gap(&mut s), (300.0 * scale()).round() as i32);
    verify!(frame(&mut s, below).y != with_first);
    // a property set after it is shown takes effect, and lays out again
    verify!(s.cx().tree.host(h).content_mut().is_some_and(|t| t.set(0, "height", &Value::real(120.0)).is_ok()));
    s.frames(1);
    compare!(gap(&mut s), (120.0 * scale()).round() as i32);
    show(&mut s, None);
    s.frames(2);
    compare!(gap(&mut s), 0);
});

rdil_test!(Dyn, a_placeholder_stands_where_a_node_could_not_be_made, {
    let mut s = screen();
    let mut t = Tree::new(None);
    let col = t.add("Column", -1).expect("a Column");
    verify!(t.add_placeholder("Gizmo", col as i32).is_some());
    show(&mut s, Some(t));
    s.frames(2);
    let it = content_item(&mut s, 1);
    compare!(text(&mut s, it), "[Gizmo]".to_string());
});

const DOC: &str = r##"{
  "type": "Column", "id": "main",
  "children": [
    { "type": "Rectangle", "id": "box", "width": 200, "height": 50, "color": "#3366ff", "radius": 8 },
    { "type": "Text", "id": "label", "text": "hello", "font": { "pixelSize": 20 } }
  ]
}"##;

rdil_test!(DynDoc, a_document_builds_the_twin, {
    let mut s = screen();
    let mut rep = BuildReport::default();
    let t = dyn_::build(DOC.as_bytes(), &mut rep, None, &BuildLimits::default());
    verify2!(t.is_some() && rep.ok(), rep.summary());
    compare!(rep.nodes, 3);
    compare!(t.as_ref().and_then(|t| t.find("label")), Some(2));
    show(&mut s, t);
    s.frames(1);
    let (host, twin, twin_box) = (s.host(), s.twin(), s.twin_box());
    compare!(frame(&mut s, host).h.round() as i32, frame(&mut s, twin).h.round() as i32);
    let bx = content_item(&mut s, 1);
    compare!(frame(&mut s, bx).w.round() as i32, frame(&mut s, twin_box).w.round() as i32);
});

rdil_test!(DynDoc, errors_name_their_path_and_the_rest_still_builds, {
    let mut rep = BuildReport::default();
    let t = dyn_::build(
        br##"{ "type": "Column", "children": [
        { "type": "Rectangle", "color": "#zz", "width": "50% - 8", "height": "12px" },
        { "type": "Gizmo" },
        { "type": "Text", "wrapMode": "Sideways", "colour": "red" },
        { "type": "Text", "children": [ { "type": "Text" } ] },
        { "repeat": "rows", "template": { "type": "Text" } },
        { "type": "Text", "onClicked": 3 } ] }"##,
        &mut rep,
        None,
        &BuildLimits::default(),
    );
    verify!(t.is_some());
    let all = rep.errors.join("\n");
    for want in ["children[0].color:", "children[1].type:", "children[2].wrapMode:", "children[2].colour:", "children[3].children:", "children[4].repeat:", "children[5].onClicked:"] {
        verify2!(all.contains(want), all);
    }
    compare!(rep.errors.len(), 7);
    verify!(t.is_some_and(|t| t.size() >= 6)); // the Gizmo's placeholder among them
    let mut bad = BuildReport::default();
    verify!(dyn_::build(b"{ \"type\": ", &mut bad, None, &BuildLimits::default()).is_none());
    verify2!(bad.errors.len() == 1 && bad.errors[0].contains("line"), bad.summary());
    let mut arr = BuildReport::default();
    verify!(dyn_::build(b"[1, 2]", &mut arr, None, &BuildLimits::default()).is_none());
});

rdil_test!(DynDoc, limits_hold_an_untrusted_document, {
    let mut lim = BuildLimits { max_depth: 8, max_nodes: 50, ..BuildLimits::default() };
    let mut deep = String::from("{\"type\":\"Text\"}");
    for _ in 0..20 {
        deep = format!("{{\"type\":\"Column\",\"children\":[{deep}]}}");
    }
    let mut r1 = BuildReport::default();
    let t1 = dyn_::build(deep.as_bytes(), &mut r1, None, &lim);
    compare!(t1.as_ref().map(Tree::size), Some(8));
    verify2!(r1.summary().contains("deeper than 8"), r1.summary());
    let mut wide = String::from("{\"type\":\"Column\",\"children\":[");
    for i in 0..200 {
        wide += if i > 0 { ",{\"type\":\"Text\"}" } else { "{\"type\":\"Text\"}" };
    }
    wide += "]}";
    let mut r2 = BuildReport::default();
    let t2 = dyn_::build(wide.as_bytes(), &mut r2, None, &lim);
    compare!(t2.as_ref().map(Tree::size), Some(50));
    compare!(r2.errors.len(), 1);
    lim.max_bytes = 16;
    let mut r3 = BuildReport::default();
    verify!(dyn_::build(wide.as_bytes(), &mut r3, None, &lim).is_none());
});

rdil_test!(DynStore, one_key_dirties_only_what_reads_it, {
    let mut s = screen();
    let st = store();
    st.borrow_mut().set("count", Json::Int(3));
    st.borrow_mut().set("accent", Json::String("#ff0000".into()));
    let mut rep = BuildReport::default();
    let t = dyn_::build(
        br#"{ "type": "Column", "children": [
        { "type": "Text", "id": "a", "text": "{@count} items of {@total}" },
        { "type": "Text", "id": "b", "text": "@title" },
        { "type": "Rectangle", "id": "c", "width": 10, "height": "@h", "color": "@accent" },
        { "type": "Text", "id": "d", "text": "@@literal" } ] }"#,
        &mut rep,
        Some(st.clone()),
        &BuildLimits::default(),
    );
    verify2!(t.is_some() && rep.ok(), rep.summary());
    show(&mut s, t);
    s.frames(1);
    let a = node_item(&mut s, "a");
    compare!(text(&mut s, a), "3 items of ".to_string());
    let d = node_item(&mut s, "d");
    compare!(text(&mut s, d), "@literal".to_string());
    compare!(st.borrow().subscriptions(), 5); // count, total, title, h, accent

    let before = st.borrow().notified();
    st.borrow_mut().set("count", Json::Int(7));
    compare!(st.borrow().notified() - before, 1);
    s.frames(1);
    compare!(text(&mut s, a), "7 items of ".to_string());
    st.borrow_mut().set("title", Json::String("Hi".into()));
    s.frames(1);
    let b = node_item(&mut s, "b");
    compare!(text(&mut s, b), "Hi".to_string());
    st.borrow_mut().set("unread", Json::Int(1));
    compare!(st.borrow().notified() - before, 2);
    st.borrow_mut().set("h", Json::Int(40));
    s.frames(1);
    let c = node_item(&mut s, "c");
    compare!(frame(&mut s, c).h.round() as i32, (40.0 * scale()).round() as i32);
    show(&mut s, None);
    s.frames(2);
    compare!(st.borrow().subscriptions(), 0);
});

rdil_test!(DynStore, a_repeat_follows_its_list, {
    let mut s = screen();
    let st = store();
    for i in 0..3 {
        st.borrow_mut().list("rows").append(row("title", Json::String(format!("row {i}"))));
    }
    let mut rep = BuildReport::default();
    let t = dyn_::build(
        br#"{ "type": "Column", "children": [
        { "type": "Text", "id": "head", "text": "head" },
        { "repeat": "@rows", "template": { "type": "Text", "text": "@.title", "height": 20 } },
        { "type": "Text", "id": "foot", "text": "foot" } ] }"#,
        &mut rep,
        Some(st.clone()),
        &BuildLimits::default(),
    );
    verify2!(t.is_some() && rep.ok(), rep.summary());
    show(&mut s, t);
    s.frames(1);
    let h = s.host();
    let copies = |s: &mut Scr| s.cx().tree.host(h).content().map_or(0, |t| t.copies(0));
    let copy_item = |s: &mut Scr, row: usize| s.cx().tree.host(h).content().and_then(|t| t.copy(0, row)).and_then(|c| c.item(0)).expect("a copy");
    compare!(copies(&mut s), 3);
    let r1 = copy_item(&mut s, 1);
    compare!(text(&mut s, r1), "row 1".to_string());
    let (head, foot) = (node_item(&mut s, "head"), node_item(&mut s, "foot"));
    let foot_y = |s: &mut Scr| {
        let (hd, ft) = (frame(s, head), frame(s, foot));
        (ft.y - (hd.y + hd.h)).round() as i32
    };
    compare!(foot_y(&mut s), (60.0 * scale()).round() as i32);

    st.borrow_mut().list("rows").insert(1, row("title", Json::String("inserted".into())));
    s.frames(1);
    compare!(copies(&mut s), 4);
    let r1 = copy_item(&mut s, 1);
    compare!(text(&mut s, r1), "inserted".to_string());
    compare!(foot_y(&mut s), (80.0 * scale()).round() as i32);
    // in the document's order: head, the rows, foot
    let col = content_item(&mut s, 0);
    let kids = s.cx().tree.get(col).map(|n| n.kids().to_vec()).unwrap_or_default();
    compare!(kids.len(), 6);
    compare!(kids.first().copied(), Some(head));
    compare!(kids.get(2).copied(), Some(r1));
    compare!(kids.get(5).copied(), Some(foot));

    st.borrow_mut().list("rows").set(0, row("title", Json::String("changed".into())));
    s.frames(1);
    let r0 = copy_item(&mut s, 0);
    compare!(text(&mut s, r0), "changed".to_string());
    st.borrow_mut().list("rows").remove(0, 2);
    s.frames(1);
    compare!(copies(&mut s), 2);
    compare!(foot_y(&mut s), (40.0 * scale()).round() as i32);
    show(&mut s, None);
    s.frames(2);
});

rdil_test!(DynStore, a_thousand_rows, {
    let mut s = screen();
    let st = store();
    for i in 0..1000 {
        st.borrow_mut().list("rows").append(row("n", Json::Int(i)));
    }
    let mut rep = BuildReport::default();
    let t = dyn_::build(
        br#"{ "type": "Column", "children": [
        { "repeat": "@rows", "template": { "type": "Row", "children": [
            { "type": "Text", "text": "{@.n}" }, { "type": "Text", "text": "{@unit}" } ] } } ] }"#,
        &mut rep,
        Some(st.clone()),
        &BuildLimits::default(),
    );
    verify2!(t.is_some() && rep.ok(), rep.summary());
    let t0 = std::time::Instant::now();
    show(&mut s, t);
    s.frames(1);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let h = s.host();
    let item = |s: &mut Scr, row: usize, node: usize| s.cx().tree.host(h).content().and_then(|t| t.copy(0, row)).and_then(|c| c.item(node)).expect("a copy's node");
    compare!(s.cx().tree.host(h).content().map_or(0, |t| t.copies(0)), 1000);
    let n999 = item(&mut s, 999, 1);
    compare!(text(&mut s, n999), "999".to_string());
    eprintln!("  1000 rows (3000 nodes): shown and laid out in {ms:.1} ms");
    // every row reads `unit`: one set reaches them all
    let before = st.borrow().notified();
    st.borrow_mut().set("unit", Json::String("kg".into()));
    compare!(st.borrow().notified() - before, 1000);
    s.frames(1);
    let u = item(&mut s, 500, 2);
    compare!(text(&mut s, u), "kg".to_string());
    show(&mut s, None);
    s.frames(2);
});

rdil_test!(DynStore, rows_appended_one_by_one_stay_in_order, {
    let mut s = screen();
    let st = store();
    let mut rep = BuildReport::default();
    let t = dyn_::build(
        br#"{ "type": "Column", "children": [
        { "type": "Text", "id": "head", "text": "head" },
        { "repeat": "@rows", "template": { "type": "Text", "text": "{@.n} {@unit}", "height": 20 } } ] }"#,
        &mut rep,
        Some(st.clone()),
        &BuildLimits::default(),
    );
    verify2!(t.is_some() && rep.ok(), rep.summary());
    show(&mut s, t);
    s.frames(1);
    let n = 5000;
    let t0 = std::time::Instant::now();
    for i in 0..n {
        st.borrow_mut().list("rows").append(row("n", Json::Int(i)));
    }
    let add_ms = t0.elapsed().as_secs_f64() * 1000.0;
    s.frames(1);
    let h = s.host();
    compare!(s.cx().tree.host(h).content().map_or(0, |t| t.copies(0)), n as i32);
    compare!(st.borrow().subscriptions(), n as usize); // each row reads `unit`
    let col = content_item(&mut s, 0);
    let kids = s.cx().tree.get(col).map(|x| x.kids().to_vec()).unwrap_or_default();
    compare!(kids.len(), n as usize + 1);
    let last = s.cx().tree.host(h).content().and_then(|t| t.copy(0, n as usize - 1)).and_then(|c| c.item(0)).expect("the last");
    compare!(kids.last().copied(), Some(last));
    compare!(text(&mut s, last), format!("{} ", n - 1));
    let t1 = std::time::Instant::now();
    for i in (n / 2..n).rev() {
        st.borrow_mut().list("rows").remove(i as i32, 1);
    }
    let rm_ms = t1.elapsed().as_secs_f64() * 1000.0;
    s.frames(1);
    compare!(s.cx().tree.host(h).content().map_or(0, |t| t.copies(0)), (n / 2) as i32);
    let kids = s.cx().tree.get(col).map(|x| x.kids().len()).unwrap_or_default();
    compare!(kids, (n / 2) as usize + 1);
    eprintln!("  {n} rows appended one by one in {add_ms:.1} ms, half removed from the end in {rm_ms:.1} ms");
    let t2 = std::time::Instant::now();
    show(&mut s, None);
    s.frames(2);
    compare!(st.borrow().subscriptions(), 0);
    eprintln!("  {} bound copies taken down in {:.1} ms", n / 2, t2.elapsed().as_secs_f64() * 1000.0);
});

rdil_test!(DynStore, numbers_in_templates_keep_their_digits, {
    let mut s = screen();
    let st = store();
    st.borrow_mut().set("price", Json::Double(1234567.5));
    st.borrow_mut().set("small", Json::Double(0.1));
    st.borrow_mut().set("count", Json::Int(3));
    let mut rep = BuildReport::default();
    let t = dyn_::build(br#"{ "type": "Text", "id": "a", "text": "{@price}|{@small}|{@count}" }"#, &mut rep, Some(st.clone()), &BuildLimits::default());
    verify2!(t.is_some() && rep.ok(), rep.summary());
    show(&mut s, t);
    s.frames(1);
    let a = content_item(&mut s, 0);
    compare!(text(&mut s, a), "1234567.5|0.1|3".to_string());
    show(&mut s, None);
    s.frames(2);
});

rdil_test!(DynHost, source_loads_an_asset, {
    fn here(p: &str) -> Option<Vec<u8>> {
        std::fs::read(format!("{}/{p}", env!("CARGO_MANIFEST_DIR"))).ok()
    }
    rdil_ui::pictures::set_asset_reader(Some(here));
    let mut s = screen();
    let h = s.sourced();
    compare!(s.cx().tree.host(h).status(), dyn_::STATUS_NULL);
    s.call_with(|k, cx, c| k.set_layout_source(cx, c, "layouts/sourced.json".into()));
    s.frames(3);
    compare!(s.cx().tree.host(h).status(), dyn_::STATUS_READY);
    compare!(s.loads(), 1);
    let first = s.cx().tree.host(h).content().and_then(|t| t.item(1)).expect("the text");
    compare!(text(&mut s, first), "from an asset".to_string());
    // a missing asset: Error, and what was shown stays
    s.call_with(|k, cx, c| k.set_layout_source(cx, c, "layouts/missing.json".into()));
    s.frames(3);
    compare!(s.cx().tree.host(h).status(), dyn_::STATUS_ERROR);
    let err = s.cx().tree.host(h).error_string().to_string();
    verify2!(err.contains("no asset"), err);
    compare!(text(&mut s, first), "from an asset".to_string());
    // "" empties it
    s.call_with(|k, cx, c| k.set_layout_source(cx, c, String::new()));
    s.frames(3);
    compare!(s.cx().tree.host(h).status(), dyn_::STATUS_NULL);
    verify!(s.cx().tree.host(h).content().is_none());
    rdil_ui::pictures::set_asset_reader(None);
});

rdil_test_main!();
