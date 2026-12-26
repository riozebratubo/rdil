#!/usr/bin/env python3
"""Second half of carry_1225e_runtime.py: `Dil.platform.dragThreshold`, how the two
new facts are read in Rust, and a style's base (controls/<style>/base.txt) in every
place that looks in the style's directory before common/. Run once.
"""
import os
import sys

ROOT = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
bad = 0


def sub(rel, old, new):
    global bad
    p = os.path.join(ROOT, rel.replace("/", os.sep))
    raw = open(p, "rb").read()
    crlf = b"\r\n" in raw
    t = raw.decode("utf-8").replace("\r\n", "\n")
    if t.count(old) != 1:
        bad += 1
        print("MISS (%d) %s: %s" % (t.count(old), rel, old.strip().splitlines()[0][:80]))
        return
    t = t.replace(old, new)
    if crlf:
        t = t.replace("\n", "\r\n")
    open(p, "wb").write(t.encode("utf-8"))


sub("rdilc/src/sema/tables.rs", """    PlatformProp { ns: "$platform", name: "isMobile", ty: TypeKind::Bool, geometry: false, read: "dil::platform::is_mobile()", version: "1u", elem: TypeKind::Unknown, value_type: None },
""", """    PlatformProp { ns: "$platform", name: "isMobile", ty: TypeKind::Bool, geometry: false, read: "dil::platform::is_mobile()", version: "1u", elem: TypeKind::Unknown, value_type: None },
    PlatformProp { ns: "$platform", name: "dragThreshold", ty: TypeKind::Real, geometry: false, read: "(double)dil::platform::drag_threshold()", version: "1u", elem: TypeKind::Unknown, value_type: None },
""")
sub("rdilc/src/emit/mod.rs", """            ("Application", "active") => ("screen::app::active(cx)".to_string(), app_v),
""", """            ("Application", "active") => ("screen::app::active(cx)".to_string(), app_v),
            ("Application", "keyboardNavigation") => ("screen::app::keyboard_navigation(cx)".to_string(), app_v),
""")
sub("rdilc/src/emit/mod.rs", """            ("$platform", "isMobile") => ("screen::platform::is_mobile(cx)".to_string(), once),
""", """            ("$platform", "isMobile") => ("screen::platform::is_mobile(cx)".to_string(), once),
            ("$platform", "dragThreshold") => ("(rdil_ui::input::DRAG_THRESHOLD_DP as f64)".to_string(), once),
""")

# ---- a style's base ------------------------------------------------------------------
sub("rdilc/src/loader.rs", """/// The directories a control is looked for in, in order.
fn control_dirs() -> Vec<String> {
    let s = settings();
    let mut d = vec![s.style.clone(), "common".to_string()];
""", """/// The style's directory and those of the styles it stands on, nearest first:
/// controls/<style>/base.txt, when there is one, names the style whose art this one
/// uses wherever it has none of its own (materialp stands on material2, with a Theme
/// and a switch of its own). common/ comes after them all. (DIL's style_dirs().)
pub fn style_dirs(controls: &str, style: &str) -> Vec<String> {
    let mut d = vec![style.to_string()];
    let mut i = 0;
    // (a chain, each read once: a style naming itself, or two each other, ends it)
    while i < d.len() && d.len() < 8 {
        let base = std::fs::read_to_string(std::path::Path::new(controls).join(&d[i]).join("base.txt")).unwrap_or_default();
        let base = base.split_whitespace().next().unwrap_or("").to_string();
        if !base.is_empty() && !d.contains(&base) {
            d.push(base);
        }
        i += 1;
    }
    d
}

/// The directories a control is looked for in, in order.
fn control_dirs() -> Vec<String> {
    let s = settings();
    let mut d = style_dirs(&s.controls, &s.style);
    d.push("common".to_string());
""")
sub("rdilc/src/build.rs", """    let mut v = vec![style, "common".to_string()];
    v.extend(opt.modules.iter().cloned());
""", """    // (the style, the styles it stands on -- base.txt -- then the shared ones)
    let mut v = crate::loader::style_dirs(&opt.controls, &style);
    v.push("common".to_string());
    v.extend(opt.modules.iter().cloned());
""")
sub("rdilc/src/lsp/server.rs", """        let controls = self.sh.controls();
        for sub in [style, "common"] {
            let dir = std::path::Path::new(&controls).join(sub);
""", """        let controls = self.sh.controls();
        let mut subs = crate::loader::style_dirs(&controls, style);
        subs.push("common".to_string());
        for sub in &subs {
            let dir = std::path::Path::new(&controls).join(sub);
""")
sub("rdilc/src/lsp/server.rs", """        let controls = self.sh.controls();
        for sub in [style.as_str(), "common"] {
            let t = std::path::Path::new(&controls).join(sub).join("theme.dil");
""", """        let controls = self.sh.controls();
        let mut subs = crate::loader::style_dirs(&controls, &style);
        subs.push("common".to_string());
        for sub in &subs {
            let t = std::path::Path::new(&controls).join(sub).join("theme.dil");
""")
sub("dil2rdil/src/dilc.rs", """    let mut dirs = vec![ctl.join(style), ctl.join("common")];
""", """    // The style, the styles it stands on (controls/<style>/base.txt), then common.
    let mut chain = vec![style.to_string()];
    let mut i = 0;
    while i < chain.len() && chain.len() < 8 {
        let base = std::fs::read_to_string(ctl.join(&chain[i]).join("base.txt")).unwrap_or_default();
        let base = base.split_whitespace().next().unwrap_or("").to_string();
        if !base.is_empty() && !chain.contains(&base) {
            chain.push(base);
        }
        i += 1;
    }
    let mut dirs: Vec<PathBuf> = chain.iter().map(|s| ctl.join(s)).collect();
    dirs.push(ctl.join("common"));
""")
sub("tools/screen-parity/gen.py", """    for d in (style, "common", "nav", "audio", "inbound", "tray"):
        p = os.path.join(controls, d, stem + ".dil")
""", """    chain = [style]
    for at in chain:        # the styles it stands on (controls/<style>/base.txt)
        base_file = os.path.join(controls, at, "base.txt")
        base = open(base_file).read().split()[:1] if os.path.exists(base_file) else []
        if base and base[0] not in chain and len(chain) < 8:
            chain.append(base[0])
    for d in chain + ["common", "nav", "audio", "inbound", "tray"]:
        p = os.path.join(controls, d, stem + ".dil")
""")
if bad:
    print("%d miss(es)" % bad)
sys.exit(1 if bad else 0)
