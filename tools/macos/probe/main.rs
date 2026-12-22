//! The Mac host's probe (see Cargo.toml): the screen runs, and every few frames the script
//! below hands rdil's view a synthesized NSEvent (rdil_sys::macos::synth) or asks AppKit
//! something; what reached the screen is logged by macprobe.dil, what AppKit answered by
//! this file ("I/probe: ..."). tools/macos/host-test.sh reads the log.

#[cfg(target_os = "macos")]
mod app {
    include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));
    include!(concat!(env!("OUT_DIR"), "/dil_host_app.rs"));

    use rdil_sys::macos::appkit::{FLAG_COMMAND, FLAG_CONTROL, ViewId};
    use rdil_sys::macos::{app as mac_app, pasteboard, synth};

    fn say(s: &str) {
        rdil_core::log::info("probe", s);
    }

    /// One step of the script at frame `n`.
    fn step(n: u32) -> bool {
        let v = ViewId::MAIN;
        match n {
            8 => synth::key(v, 0x26, "j", "j", FLAG_COMMAND),
            10 => synth::key(v, 0x21, "[", "[", FLAG_COMMAND),
            12 => synth::key(v, 0x35, "\u{1b}", "\u{1b}", 0),
            14 => synth::click(v, 10.0, 20.0, 0, 0),
            16 => synth::click(v, 30.0, 40.0, 0, FLAG_CONTROL),
            18 => synth::scroll_precise(v, 50.0, 50.0, 80),
            // the field: dp (20, 120) at Theme.desktopScale 0.8 on a 1x display
            20 => synth::click(v, 60.0, 110.0, 0, 0),
            24 => synth::mark(v, "にほん"),
            26 => {
                let (marked, _, _) = synth::ime_ranges(v);
                say(&format!("marked {marked}"));
                synth::commit(v, "日本");
            }
            28 => {
                let (marked, _, _) = synth::ime_ranges(v);
                say(&format!("marked after commit {marked}"));
                synth::mark(v, "e");
            }
            30 => synth::commit(v, "é"),
            32 => {
                let (_, at, len) = synth::ime_ranges(v);
                say(&format!("selected range {at},{len}"));
            }
            34 => say(&format!("menu Edit/Select All {}", mac_app::perform_menu("Edit/Select All"))),
            36 => say(&format!("menu Edit/Copy {}", mac_app::perform_menu("Edit/Copy"))),
            // only whether it is the field's: never what else the person had on it
            38 => say(&format!("pasteboard is the field's {}", pasteboard::read_string().as_deref() == Some("日本é"))),
            39 => {
                use rdil_host_macos::fonts;
                let (cjk, sym, mono, none) = rdil_render::font::with(|f| (fonts::fallback_face(f, '中' as u32).is_some(), fonts::fallback_face(f, '⌘' as u32).is_some(), fonts::system_face(f, "monospace", 400, false).is_some(), fonts::system_face(f, "No Such Family DIL", 400, false).is_none()));
                say(&format!("fonts cjk {cjk} symbol {sym} monospace {mono} unknown refused {none}"));
            }
            40 => {
                let a = mac_app::appearance();
                say(&format!("accent alpha {:x} dark {}", a.accent >> 24, a.dark));
                let m = mac_app::menu_titles();
                say(&format!("menus {}", m.iter().map(|x| x.0.as_str()).collect::<Vec<_>>().join(",")));
            }
            // a client's first ask turns the names on: the tree is there from the next frame
            #[cfg(feature = "accessibility")]
            42 => {
                let _ = rdil_sys::macos::ax::describe();
            }
            #[cfg(feature = "accessibility")]
            44 => {
                let tree = rdil_sys::macos::ax::describe();
                let has = |role: &str, label: &str| tree.iter().any(|(r, l, _)| r == role && l == label);
                say(&format!("ax nodes {} button {} checkbox {} field {}", tree.len(), has("AXButton", "Press me"), has("AXCheckBox", "Check"), tree.iter().any(|(r, _, _)| r == "AXTextField")));
            }
            #[cfg(feature = "accessibility")]
            46 => say(&format!("ax press {}", rdil_sys::macos::ax::press("Press me"))),
            #[cfg(feature = "accessibility")]
            48 => {
                let tree = rdil_sys::macos::ax::describe();
                let v = tree.iter().find(|(r, l, _)| r == "AXCheckBox" && l == "Check").map(|t| t.2.clone()).unwrap_or_default();
                say(&format!("ax checkbox value {v}"));
            }
            52 => return false,
            _ => {}
        }
        true
    }

    pub fn run() -> std::process::ExitCode {
        // what the pasteboard had, put back at the end
        let before = pasteboard::read_string();
        let mut n = 0u32;
        let rc = dil_start(|app| {
            app.run_with::<macprobe::Macprobe>(move |cx| {
                n += 1;
                cx.tree.want_next_frame();
                if !step(n) {
                    say("done");
                    rdil::host::quit();
                }
            })
        });
        if let Some(b) = before {
            pasteboard::write(&[(rdil_sys::macos::appkit::PB_STRING.to_string(), b.into_bytes())], &[]);
        }
        rc
    }
}

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    app::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {}
