//! The controls library, compiled whole in every style this build asks for (a cargo
//! feature a style), each into its own folder of OUT_DIR with reflection, plus the
//! suite's own screens against it.

/// The suite's screens: compiled in every style built.
const SCREENS: &[&str] = &["screens/basic-test.dil", "screens/flow-probe.dil", "screens/stack-probe.dil", "screens/stack-resize-probe.dil", "screens/signals-test.dil", "screens/calendar-test.dil", "screens/checkables-1111-probe.dil", "screens/combo-bar-1118-probe.dil", "screens/layout-order-1121-probe.dil", "screens/menu-hidden-row-probe.dil", "screens/menu-based-probe.dil", "screens/delay-link-test.dil", "screens/glyph-1121-probe.dil", "screens/common-1115-probe.dil", "screens/navctl-1111-probe.dil", "screens/mirror-1112-probe.dil", "screens/buttons-1115-probe.dil", "screens/touch-1115-probe.dil", "screens/wheel-1115-probe.dil", "screens/text-test.dil", "screens/keyboard-test.dil", "screens/overlay-test.dil", "screens/nav-test.dil", "screens/controls-test.dil", "screens/review-1123c-probe.dil", "screens/review-1124b-probe.dil", "screens/review-1123f-probe.dil", "screens/review-1124c-probe.dil", "screens/menu-cascade-probe.dil", "screens/review-1123b-probe.dil", "screens/review-1125-probe.dil", "screens/fix-probe.dil", "screens/fix-1225b-probe.dil", "screens/fix-1225c-probe.dil", "screens/fix-1225d-probe.dil", "screens/fix-1231-probe.dil", "screens/fix-1231b-probe.dil", "screens/fix-0101c-probe.dil", "screens/fix-0101e-probe.dil", "screens/fix-0101f-probe.dil", "screens/review-1124d-probe.dil", "screens/icon-test.dil", "screens/icon-sheet.dil", "screens/editable-toolbar-1121-probe.dil", "screens/review-1123d-probe.dil", "screens/ctl-1112-probe.dil", "screens/review-1123e-probe.dil", "screens/review-1124-probe.dil", "screens/split-probe.dil", "screens/split-menu-probe.dil", "screens/swipe-probe.dil", "screens/color-picker-probe.dil", "screens/dial-angles-probe.dil", "screens/links_element.dil", "screens/overlay_a11y.dil", "screens/dp33-probe.dil", "screens/mob33-probe.dil", "screens/win33-probe.dil", "screens/appbar-probe.dil", "screens/autocomplete-probe.dil", "screens/nav-probe.dil", "screens/pull-probe.dil", "screens/sheet-probe.dil", "screens/skeleton-probe.dil", "screens/datepicker-probe.dil", "screens/controls-fixes-test.dil", "screens/controls-fixes2-test.dil", "screens/controls-pass3-probe.dil", "screens/controls-1006-probe.dil", "screens/rtl-look.dil", "screens/controls-1006b-probe.dil", "screens/controls-1007-probe.dil", "screens/controls-1007-e2e.dil", "screens/controls-1007b-probe.dil", "screens/controls-1007c-probe.dil", "screens/controls-1007c-matyou-probe.dil", "screens/controls-1007d-probe.dil", "screens/controls-1007e-probe.dil", "screens/controls-1007f-probe.dil", "screens/controls-1007g-probe.dil", "screens/controls-1008-probe.dil", "screens/controls-1008b-probe.dil", "screens/controls-1008c-probe.dil", "screens/controls-1008d-probe.dil", "screens/controls-1011-probe.dil", "screens/controls-1021-probe.dil", "screens/controls-1021b-probe.dil", "screens/controls-1021c-probe.dil", "screens/controls-1021e-probe.dil", "screens/controls-1022-probe.dil", "screens/controls-1121-probe.dil", "screens/controls-1121b-probe.dil", "screens/controls-1121d-probe.dil", "screens/controls-1122-probe.dil", "screens/controls-1122b-probe.dil", "screens/ripple-1122b-probe.dil", "screens/controls-1122c-probe.dil", "screens/controls-1122d-probe.dil", "screens/spinner-1122d-probe.dil", "screens/style-1122d-probe.dil", "screens/controls-1122e-probe.dil", "screens/controls-1122f-probe.dil", "screens/tap-passive.dil", "screens/repbutton.dil", "screens/combo-current-probe.dil", "screens/btn-align-probe.dil", "screens/textarea-scroll-probe.dil", "screens/textarea-top-1009.dil", "screens/textarea-clip-1009.dil", "screens/textsel-swipe-1009.dil", "screens/timepicker-toggle.dil", "screens/table-1004.dil", "screens/tree-1004.dil", "screens/elastic-1009.dil", "screens/settings-elastic-1020.dil", "screens/compat-1010-probe.dil", "screens/keys-1004.dil", "screens/bg-input-probe.dil", "screens/dialog-size-probe.dil", "screens/watch-probe.dil", "screens/segmented-probe.dil", "screens/slot-focus-probe.dil", "screens/outline-gap-probe.dil", "screens/cursor-1229-probe.dil", "screens/scale-hidden-probe.dil"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // the pictures the screens name, compiled in at build time
    println!("cargo:rerun-if-changed=screens/svgs");
    // The icons a screen names while running (icon-test's `named`, icon-sheet's
    // "icons/{modelData}.svg"): an app's, as DIL's icon-dtest.ps1 compiles them
    // (`dilc --compile-icons`), into OUT_DIR/dil_icons.rs for lib.rs's `icons`.
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/tests/app-data/d2/icons/manifest.txt");
    println!("cargo:rerun-if-changed={manifest}");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    if rdilc::icons_mode::compile_icons(std::path::Path::new(manifest), &out, None) != 0 {
        panic!("rdilc --compile-icons failed on {manifest}");
    }
    let tolerant = std::env::var_os("CARGO_FEATURE_TOLERANT").is_some();
    // the `a11y` feature: the controls write their Accessible.* (DIL's DIL_ACCESSIBILITY=1)
    let accessibility = std::env::var_os("CARGO_FEATURE_A11Y").is_some();
    let cases = if std::env::var_os("CARGO_FEATURE_CASES").is_some() { prepare_cases(&out) } else { Vec::new() };
    for style in ["simple", "material", "cupertino", "fluent", "materialyou", "material2", "materialp"] {
        if std::env::var_os(format!("CARGO_FEATURE_{}", style.to_uppercase())).is_none() {
            continue;
        }
        // (spinner-1122d-probe names the Material You spinner's own properties; its test
        // asks for that feature)
        // (ripple-1122b-probe reads a StateLayer's `grow` and `fade`: the Material
        // family's has them, materialp's being material2's)
        let rippled = matches!(style, "material" | "materialyou" | "material2" | "materialp");
        let mut files: Vec<&str> = SCREENS.iter().copied().filter(|s| style == "materialyou" || !s.ends_with("spinner-1122d-probe.dil")).filter(|s| rippled || !s.ends_with("ripple-1122b-probe.dil")).collect();
        files.extend(cases.iter().filter(|(_, styles)| styles.iter().any(|s| s == style)).map(|(p, _)| p.as_str()));
        rdilc::build::app(
            &files,
            &rdilc::build::Options {
                hooks: true,
                style: style.to_string(),
                // The opt-in element sets with controls of their own hold native objects of
                // their modules' crates: inbound (rdil-ui's) and tray (rdil-tray) from
                // R14h, audio (rdil-audio) from R14i; nav's are tests/controls-nav's.
                modules: vec!["inbound".into(), "tray".into(), "audio".into()],
                out_sub: style.to_string(),
                all_controls: true,
                tolerant,
                accessibility,
                ..Default::default()
            },
        );
    }
}

/// The `cases` feature: DIL's tests/controls-core/cases that rdilc emits (`// expect: ok`
/// or `warning:`), compiled with the screens in the styles each names -- cases.ps1's
/// syntax check of the C++ (tools/controls-dev/cases.py checks what rdilc says). Each is
/// copied into OUT_DIR/cases with its top-level components renamed `<Name>_<case>`: 33
/// of them are called Screen, and one app holds one of each name. Their pictures
/// (cases/svgs) go with them.
fn prepare_cases(out: &std::path::Path) -> Vec<(String, Vec<String>)> {
    let dir = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil/tests/controls-core/cases"));
    println!("cargo:rerun-if-changed={}", dir.display());
    let to = out.join("cases");
    let _ = std::fs::create_dir_all(to.join("svgs"));
    if let Ok(svgs) = std::fs::read_dir(dir.join("svgs")) {
        for f in svgs.flatten() {
            let _ = std::fs::copy(f.path(), to.join("svgs").join(f.file_name()));
        }
    }
    let mut list = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else { return list };
    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "dil")).collect();
    paths.sort();
    for p in paths {
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        let mut lines = text.lines();
        let want = lines.next().unwrap_or("").trim().strip_prefix("// expect:").map(str::trim).unwrap_or("");
        if want != "ok" && !want.starts_with("warning:") {
            continue;
        }
        let styles = match lines.next().unwrap_or("").trim().strip_prefix("// style:").map(str::trim) {
            Some("both") => vec!["material".to_string(), "simple".to_string()],
            Some(s) => vec![s.to_string()],
            None => vec!["material".to_string()],
        };
        let case = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // the names it defines at the top level: `Name : Base {` or `Name {` at column 0
        let names: Vec<String> = text.lines().filter_map(|l| {
            let id: String = l.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let rest = l[id.len()..].trim_start();
            (id.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && (rest.starts_with(':') || rest.starts_with('{'))).then_some(id)
        }).collect();
        let renamed = rename_words(&text, &names, &case);
        let dest = to.join(format!("{case}.dil"));
        if std::fs::read_to_string(&dest).ok().as_deref() != Some(renamed.as_str()) {
            let _ = std::fs::write(&dest, renamed);
        }
        list.push((dest.to_string_lossy().into_owned(), styles));
    }
    list
}

/// `text` with each whole word in `names` given `_<case>` after it, outside strings and
/// comments.
fn rename_words(text: &str, names: &[String], case: &str) -> String {
    let b = text.as_bytes();
    let mut o = String::with_capacity(text.len() + 64);
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            o.push_str(&text[start..i]);
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            let start = i;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            o.push_str(&text[start..i]);
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = &text[start..i];
            o.push_str(word);
            if names.iter().any(|n| n == word) {
                o.push('_');
                o.push_str(case);
            }
        } else {
            let ch = text[i..].chars().next().unwrap_or(' ');
            o.push(ch);
            i += ch.len_utf8();
        }
    }
    o
}
