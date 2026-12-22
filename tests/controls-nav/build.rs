//! DIL's navtest: its screens compiled against routes.nav, with the app's LINKS (DIL's
//! `dil_add_test(navtest ... ROUTES routes.nav LINKS "myapp:" "https://example.com/app")`).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    rdilc::build::app(
        &["pages.dil", "shell.dil", "persist_shell.dil", "split_shell.dil", "window_shell.dil"],
        &rdilc::build::Options { routes: vec!["routes.nav".into()], links: vec!["myapp:".into(), "https://example.com/app".into()], ..Default::default() },
    );
}
