//! Dil.callLater() (dilc's `later_` and dil_run_later_), and Toast, Notification and Work
//! against rdil_ui::screen.

use super::{Emitter, Ek, Info, snake};
use crate::ast::{Builtin as B, Expr, Type, TypeKind};
use std::fmt::Write as _;

const S: &str = "rdil_ui::screen";

impl Emitter<'_> {
    /// Whether anything in the file calls Dil.callLater.
    pub(super) fn calls_later(&self) -> bool {
        self.infos.iter().any(|i| !i.later.is_empty())
    }

    /// Whether a frame has queues to run here: this file's, or what an imported one's
    /// components queued (their file is compiled without knowing of this one).
    fn runs_later(&self) -> bool {
        self.calls_later() || self.file_uses_me() || self.f.components.iter().any(|c| c.imported)
    }

    pub(super) fn later_fields(&self) -> (&'static str, &'static str) {
        if self.calls_later() { ("    /// functions Dil.callLater() has queued (64 at most)\n    dil_later: u64,\n", "            dil_later: 0,\n") } else { ("", "") }
    }

    /// In build(), once the frame's recompute is done.
    pub(super) fn later_run(&self) -> &'static str {
        if self.runs_later() { "        self.run_later(cx, c, &mut NoUp); // whatever Dil.callLater() queued this frame\n" } else { "" }
    }

    /// `run_later`: this one's queue, then what the components it holds queued. Says
    /// whether anything ran.
    pub(super) fn later_method(&self, o: &mut String, info: &Info, name: &str) {
        // every component has it: an importer asks without knowing whether it queues
        if !self.runs_later() {
            let _ = writeln!(o, "\n    #[allow(unused_variables)]\n    pub fn run_later(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) -> bool {{\n        false\n    }}");
            return;
        }
        let mut own = String::new();
        for (i, &fr) in info.later.iter().enumerate() {
            let fd = crate::sema::members::func_decl(self.f, fr);
            let up = if self.takes_up(fd) { ", up" } else { "" };
            let _ = writeln!(own, "            if dil_due & (1u64 << {i}) != 0 {{\n                let _ = self.fn_{}(cx, c{up});\n            }}", snake(&fd.name).trim_start_matches("r#"));
        }
        let mut held = String::new();
        // (in the order they are written, those in blocks among them)
        let all: Vec<&crate::ast::Element> = info.elements.iter().map(|&id| self.el(id)).filter(|e| e.instance_of.is_some()).collect();
        for run in all.chunk_by(|a, b| a.owning_repeat.is_none() && b.owning_repeat.is_none()) {
            if run[0].owning_repeat.is_some() {
                held.push_str(&self.ask_copies(run[0], "Later", Some("dil_held = true;")));
            } else {
                held.push_str(&self.ask_kids(run, "Later", Some("dil_held = true;")));
            }
        }
        // ...and then what was created
        if info.elements.iter().any(|&e| self.el(e).create_target || self.el(e).push_target) {
            held.push_str(&self.created_later(info));
        }
        let queue = if self.calls_later() {
            format!("        for _ in 0..8 {{\n            let dil_due = std::mem::take(&mut self.dil_later);\n            if dil_due == 0 {{\n                break;\n            }}\n            dil_ran = true;\n{own}            self.update(cx, c, up);\n        }}\n")
        } else {
            String::new()
        };
        // what callbacks queued through `self.me()` (D77), each with this one's native view
        let me = if self.uses_me(info) {
            format!("        let mut dil_me_ran = false;\n        while let Some(dil_f) = rdil_ui::me::take(cx, self.root()) {{\n            if let Ok(dil_f) = dil_f.downcast::<Box<dyn FnOnce(&mut {name}Native<'_>)>>() {{\n                (*dil_f)(&mut {name}Native {{ this: &mut *self, cx: &mut *cx, c, up: Some(&mut *up) }});\n                dil_me_ran = true;\n            }}\n        }}\n        if dil_me_ran {{\n            dil_ran = true;\n            self.update(cx, c, up);\n            cx.tree.want_next_frame(); // a holder polls what was written here\n        }}\n")
        } else {
            String::new()
        };
        let _ = writeln!(
            o,
            "\n    #[allow(unused_variables, unused_mut, clippy::all)]\n    pub fn run_later(&mut self, cx: &mut Cx, c: &Ctx, up: &mut dyn {name}Up) -> bool {{\n        let mut dil_ran = false;\n{me}{queue}        let mut dil_held = false;\n{held}        if dil_held {{\n            self.update(cx, c, up);\n            dil_ran = true;\n        }}\n        dil_ran\n    }}"
        );
    }

    /// Dil.callLater, Toast.*, SystemToast.*, Notification.* and Work.*. Each argument is
    /// worked out before the context is handed over.
    pub(super) fn later_call(&self, e: &Expr) -> Option<String> {
        let k = Ek::default();
        let real = Type::of(TypeKind::Real);
        let int = Type::of(TypeKind::Int);
        let s = |i: usize| e.a.get(i).map_or("String::new()".to_string(), |a| self.as_string(a, k));
        let n = |i: usize| e.a.get(i).map_or("0".to_string(), |a| format!("(({}) as i32)", self.as_type(a, &int, k)));
        let f = |i: usize| e.a.get(i).map_or("0.0".to_string(), |a| format!("(({}) as f64)", self.as_type(a, &real, k)));
        let with = |args: Vec<String>, call: &str| {
            let lets: String = args.iter().enumerate().map(|(i, a)| format!("let dil_a{i} = {a}; ")).collect();
            format!("{{ {lets}{S}::{call} }}")
        };
        Some(match e.builtin {
            B::CallLater => format!("{{ self.dil_later |= 1u64 << {}; cx.tree.want_next_frame() }}", e.prop_index),
            B::ToastShow => {
                let args = [s(0), n(1)];
                format!("{{ let dil_a0 = {}; let dil_a1 = {}; rdil_ui::toast::show(cx, &dil_a0, dil_a1) }}", args[0], args[1])
            }
            B::SystemToastShow => with(vec![s(0), n(1)], "notify::system_toast(cx, &dil_a0, dil_a1)"),
            B::NotificationShow => with(vec![s(0), s(1), s(2)], "notify::show(cx, &dil_a0, &dil_a1, &dil_a2)"),
            B::NotificationSchedule => {
                let at = e.a.get(2).map_or("0.0".to_string(), |a| format!("(({}).to_epoch_ms() as f64)", self.ex(a, k)));
                with(vec![s(0), s(1), at, s(3)], "notify::schedule_at(cx, &dil_a0, &dil_a1, dil_a2, &dil_a3)")
            }
            B::NotificationScheduleIn => with(vec![s(0), s(1), f(2), s(3)], "notify::schedule_in(cx, &dil_a0, &dil_a1, dil_a2, &dil_a3)"),
            B::NotificationCancel => with(vec![n(0)], "notify::cancel(cx, dil_a0)"),
            B::NotificationCancelAll => with(vec![], "notify::cancel_all(cx)"),
            B::NotificationRequestPermission => with(vec![], "notify::request_permission(cx)"),
            B::WorkSchedule => with(vec![s(0), s(1), f(2)], "work::schedule(cx, &dil_a0, &dil_a1, dil_a2, 0.0)"),
            B::WorkSchedulePeriodic => with(vec![s(0), s(1), f(2)], "work::schedule(cx, &dil_a0, &dil_a1, 0.0, dil_a2)"),
            B::WorkCancel => with(vec![s(0)], "work::cancel(cx, &dil_a0)"),
            B::WorkDownload => with(vec![s(0), s(1), s(2)], "work::download(cx, &dil_a0, &dil_a1, &dil_a2)"),
            B::WorkSystemDownload => with(vec![s(0), s(1), s(2)], "work::system_download(cx, &dil_a0, &dil_a1, &dil_a2)"),
            B::WorkCancelDownload => with(vec![n(0)], "work::cancel_download(cx, dil_a0)"),
            // Dil.taskbarProgress.*: a Window last when given (none: the app's own)
            B::TaskbarAvailable => "rdil_ui::taskbar::available(cx)".to_string(),
            B::TaskbarStart | B::TaskbarPause | B::TaskbarError | B::TaskbarEnd => {
                let f = match e.builtin {
                    B::TaskbarStart => "start",
                    B::TaskbarPause => "pause",
                    B::TaskbarError => "error",
                    _ => "end",
                };
                let w = e.a.first().map_or("None".to_string(), |a| self.ex(a, k));
                format!("{{ let dil_w = {w}; rdil_ui::taskbar::{f}(cx, dil_w) }}")
            }
            B::TaskbarSet => {
                let w = e.a.get(1).map_or("None".to_string(), |a| self.ex(a, k));
                format!("{{ let dil_p = {}; let dil_w = {w}; rdil_ui::taskbar::set(cx, dil_p, dil_w) }}", f(0))
            }
            _ => return None,
        })
    }
}
