//! dil2rdil over its fixture (tests/fixtures/mini): one of each pattern it translates, and
//! what it must write for each. Needs dilc (DIL's build/dilc) and libclang
//! (fetch-libclang.ps1); says so and passes when either is missing. Whether the result
//! compiles is tests/dil2rdil/convert-samples.ps1's (-Apps dil2rdil\tests\fixtures\mini).

use std::path::PathBuf;

fn rust() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn read(p: &PathBuf) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn converts_the_fixture() {
    let rust = rust();
    let repo = rust.parent().unwrap().join("dil"); // the sibling DIL checkout, where dilc is built (as main.rs)
    if dil2rdil::dilc::find_dilc(&repo).is_none() || dil2rdil::clang::find(&rust).is_none() {
        eprintln!("skipped: no dilc or no libclang here");
        return;
    }
    let out = std::env::temp_dir().join("dil2rdil-test-mini");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let o = dil2rdil::convert::Options {
        app_dir: rust.join("dil2rdil/tests/fixtures/mini"),
        out_dir: out.clone(),
        rust: rust.clone(),
        dilc: None,
        dil_root: None,
        libclang: None,
        keep_gen: false,
        verbose: false,
    };
    let r = dil2rdil::convert::convert(&o).expect("converted");
    assert_eq!(r.todo_count(), 0, "{}", r.markdown());
    assert!(r.natives.iter().all(|(_, f)| f.is_empty()));

    let app = read(&out.join("app.rs"));
    let has = |text: &str, what: &str| assert!(text.contains(what), "missing `{what}` in:\n{text}");
    // a template over the screen: one copy, taking the component's native view (D77)
    has(&app, "pub fn bump(s: &mut crate::mini::MiniNative<'_>)");
    has(&app, "s.set_count(");
    // a global: a thread-local borrowed for one expression
    has(&app, "pub static STATE: std::cell::RefCell<crate::app::State>");
    has(&app, "crate::app::STATE.with_borrow_mut(|state| state.count += 1)");
    // the screen kept for later, written in the callback through me() (D77)
    has(&app, "let screen = s.me();");
    has(&app, "rdil_net::get(s.cx(), &dil_a1, dil_cb1)");
    has(&app, "screen.with(cx, move |screen| {");
    has(&app, "screen.set_name(r.summary());");
    // an app model (D78): a slot, the rows, the id a bind takes; cx where it is wanted
    has(&app, "static M: rdil_ui::model::AppModelSlot<crate::mini::Row>");
    has(&app, "pub fn table(cx: &mut rdil_ui::Cx) -> rdil_ui::model::AppRows<'_, crate::mini::Row>");
    has(&app, "crate::app::table(cx).id()");
    has(&app, "crate::app::table(cx).assign(rs);");
    // the .dil's own struct's fields (rdilc's names), a string joined
    has(&app, "r.label = format!(\"row {}\", i.to_string().as_str());");
    // an accessor: its static a thread-local, its lazy start run before each borrow
    has(&app, "pub static TALLY: std::cell::RefCell<crate::app::Tally>");
    has(&app, "pub fn tally_init() {");
    has(&app, "{ crate::app::tally_init(); crate::app::TALLY.with_borrow_mut(|tally| tally.hits += n) }");
    // snprintf into a char buffer is format!, the UTF-8 bytes of the literal a char
    has(&app, "buf = format!(\"{:03} × {:.1}%\", ");
    // a struct with its initialisers as Default
    has(&app, "r#where: \".\".to_string(),");

    let dil = read(&out.join("mini.dil"));
    has(&dil, "crate::app::bump(self);");
    has(&dil, "crate::app::fill(self.cx(), n);");
    has(&dil, "let mut y: i32 = crate::app::twice(x);");
    has(&dil, "bind \"crate::app::STATE.with_borrow_mut(|state| (state.count))\"");
    has(&dil, "bind \"(crate::app::rows(cx))\"");
    // the component that is written later says so, for rdilc's me()
    has(&dil, "self.me()");
    // the C++ the file-level block held, kept as a comment
    has(&dil, "// C++: #include \"mini_app.h\"");

    let main = read(&out.join("main.rs"));
    has(&main, "app.with_cx(|cx| {");
    has(&main, "rdil_ui::screen::platform::files_dir(cx).to_string()");
    has(&main, "app.run_with::<mini::Mini>(move |cx: &mut rdil_ui::Cx| {");

    let cargo = read(&out.join("Cargo.toml"));
    has(&cargo, "rdil-net = \"1\"");
    has(&cargo, "version = \"2.1.0\"");
    has(&cargo, "version_code = 7");
    let build = read(&out.join("build.rs"));
    has(&build, "rdilc::build::app(\n        &[\"mini.dil\"],");
    assert!(out.join("dil2rdil-report.md").exists());
    assert!(out.join("android.rs").exists());
    assert!(out.join("WindowsManifest.json").exists());
}
