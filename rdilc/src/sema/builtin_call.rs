//! Builtins, the calls (dil_sema.cpp 36438..37779): builtin_call(), the one switch over
//! every Builtin; each is checked here and becomes one expression of the runtime's.

use super::builtin_names::all_int;
use super::check::note_platform_read;
use super::element_tables::permission_prop;
use super::env::Env;
use super::run::Sema;
use super::tables::kPlatform;
use super::types::plain_string;
use crate::ast::*;
use crate::parser::{type_is_number, type_name};

fn ty(k: TypeKind) -> Type {
    Type::of(k)
}

fn set(e: &mut Expr, t: Type) -> Type {
    e.ty = t;
    e.ty.clone()
}

fn window_type() -> Type {
    Type { kind: TypeKind::Element, name: "Window".into(), ..Type::default() }
}

impl Sema<'_> {
    /// `check(*e.a[i], sub, want)` with sub = env, length false: an argument.
    fn arg(&mut self, f: &mut File, e: &mut Expr, env: &Env, i: usize, want: Type) -> Type {
        let mut sub = env.clone();
        sub.length = false;
        self.check(f, &mut e.a[i], &mut sub, want)
    }

    /// The same, given as a value (check_assign).
    fn arg_assign(&mut self, f: &mut File, e: &mut Expr, env: &Env, i: usize, want: &Type) -> Type {
        let mut sub = env.clone();
        sub.length = false;
        self.check_assign(f, &mut e.a[i], &mut sub, want)
    }

    fn require_arg(&mut self, f: &File, e: &Expr, i: usize, got: &Type, want: &Type, what: &str) {
        self.require_assignable(f, got, want, e.a[i].loc, what);
    }

    /// A handler's call that reaches outside the screen: marked as writing, or refused in a
    /// binding with dilc's "changes"/"shows" wording.
    fn handler_only(&mut self, e: &Expr, env: &Env, what: &str, does: &str) {
        if env.fn_ >= 0 {
            self.wrote(env, &format!("calls '{what}()'"));
        } else if env.slot.is_some() {
            self.d.error(e.loc, format!("'{what}' {does} something outside the screen, so it belongs in a handler rather than a binding"));
        }
    }

    pub fn builtin_call(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, id: Builtin, what: &str) -> Type {
        use Builtin as B;
        use TypeKind as K;
        e.callee = Callee::Builtin;
        e.builtin = id;
        let date = self.struct_named(f, "date");

        match id {
            // Any number of arguments from one up, as JavaScript's take.
            B::Min | B::Max => {
                let k = if self.number_args(f, e, env, what, 1, 64) && all_int(e) { K::Int } else { K::Real };
                set(e, ty(k))
            }
            B::Abs => {
                let k = if self.number_args(f, e, env, what, 1, 1) && all_int(e) { K::Int } else { K::Real };
                set(e, ty(k))
            }
            B::Floor | B::Ceil | B::Round | B::Trunc => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Real));
                set(e, ty(K::Int))
            }
            B::Sqrt | B::Sin | B::Cos | B::Log | B::Exp | B::Tan | B::Asin | B::Acos | B::Atan | B::Log2 | B::Log10 | B::Cbrt => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Real));
                set(e, ty(K::Real))
            }
            // -1, 0 or 1 -- an int when it is given one.
            B::Sign => {
                let k = if self.number_args(f, e, env, what, 1, 1) && all_int(e) { K::Int } else { K::Real };
                set(e, ty(k))
            }
            B::Hypot => {
                self.builtin_args(f, e, env, what, 1, 64, &ty(K::Real));
                set(e, ty(K::Real))
            }
            // [0, 1), a new one each time it is called.
            B::Random => {
                self.builtin_args(f, e, env, what, 0, 0, &ty(K::Real));
                set(e, ty(K::Real))
            }
            B::Pow | B::Atan2 => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::Real));
                set(e, ty(K::Real))
            }
            // Dil.rgba(r, g, b) is opaque.
            B::Rgba | B::Hsla | B::Hsva | B::Oklch => {
                self.builtin_args(f, e, env, what, 3, 4, &ty(K::Real));
                set(e, ty(K::Color))
            }
            // One colour's OKLCH lightness, chroma or hue, or its luminance.
            B::OklchL | B::OklchC | B::OklchH | B::Luminance => {
                if e.a.len() != 1 {
                    self.d.error(e.loc, format!("'{what}' takes 1 argument, a colour"));
                }
                if !e.a.is_empty() {
                    let got = self.arg_assign(f, e, env, 0, &ty(K::Color));
                    self.require_arg(f, e, 0, &got, &ty(K::Color), &format!("the argument of '{what}'"));
                }
                set(e, ty(K::Real))
            }
            // Two colours, or strings naming them, the same colour.
            B::ColorEqual => {
                if e.a.len() != 2 {
                    self.d.error(e.loc, format!("'{what}' takes 2 argument(s), two colours"));
                }
                for i in 0..e.a.len().min(2) {
                    let got = self.arg_assign(f, e, env, i, &ty(K::Color));
                    let which = if i > 0 { "second" } else { "first" };
                    self.require_arg(f, e, i, &got, &ty(K::Color), &format!("the {which} argument of '{what}'"));
                }
                set(e, ty(K::Bool))
            }
            // Canvas (F2). getContext() takes "2d" and returns the context;
            // its own methods take real coordinates and answer nothing.
            B::CanvasGetContext => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                let t = self.struct_named(f, "canvasctx");
                set(e, t)
            }
            B::CanvasReset | B::CanvasBeginPath | B::CanvasClosePath | B::CanvasStroke | B::CanvasFill => {
                self.builtin_args(f, e, env, what, 0, 0, &ty(K::Real));
                set(e, ty(K::Void))
            }
            B::CanvasMoveTo | B::CanvasLineTo => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::Real));
                set(e, ty(K::Void))
            }
            B::CanvasBezierCurveTo => {
                self.builtin_args(f, e, env, what, 6, 6, &ty(K::Real));
                set(e, ty(K::Void))
            }
            B::MakePoint | B::MakeSize | B::MakeVector2D => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::Real));
                let n = match id {
                    B::MakePoint => "point",
                    B::MakeSize => "size",
                    _ => "vector2d",
                };
                let t = self.struct_named(f, n);
                set(e, t)
            }
            B::MakeRect => {
                self.builtin_args(f, e, env, what, 4, 4, &ty(K::Real));
                let t = self.struct_named(f, "rect");
                set(e, t)
            }
            B::MakeVector3D => {
                self.builtin_args(f, e, env, what, 3, 3, &ty(K::Real));
                let t = self.struct_named(f, "vector3d");
                set(e, t)
            }
            // Dil.matrix4x4(): the identity; or sixteen numbers, a row at a time.
            B::MakeMatrix4x4 => {
                if !e.a.is_empty() && e.a.len() != 16 {
                    self.d.error(e.loc, "Dil.matrix4x4 takes sixteen numbers, a row at a time, or none for the identity");
                }
                self.builtin_args(f, e, env, what, 0, 16, &ty(K::Real));
                let t = self.struct_named(f, "matrix4x4");
                set(e, t)
            }
            B::MakeVector4D => {
                self.builtin_args(f, e, env, what, 4, 4, &ty(K::Real));
                let t = self.struct_named(f, "vector4d");
                set(e, t)
            }
            B::MaterialColor => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::Int));
                set(e, ty(K::Color))
            }
            // (elevation, which of the three shadows): one number of Material 2's
            // elevation table, in dp.
            B::MaterialShadowOffset | B::MaterialShadowBlur | B::MaterialShadowSpread => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::Real));
                set(e, ty(K::Real))
            }
            B::MaterialShade => {
                let n = e.a.len();
                if n != 3 {
                    self.d.error(e.loc, format!("'{what}' takes 3 argument(s) -- a colour, a shade and whether the theme is dark -- got {n}"));
                }
                let want = [ty(K::Color), ty(K::Int), ty(K::Bool)];
                for i in 0..n.min(3) {
                    let got = self.arg_assign(f, e, env, i, &want[i]);
                    self.reject_percent(&e.a[i]);
                    self.require_arg(f, e, i, &got, &want[i], &format!("argument {} of '{what}'", i + 1));
                }
                set(e, ty(K::Color))
            }
            B::Darker | B::Lighter | B::Alpha | B::Tint | B::Contrasting => {
                // The first argument is a colour and the second is a colour for tint and a
                // number for the rest.
                let least = if id == B::Darker || id == B::Lighter { 1 } else { 2 };
                let n = e.a.len();
                if n < least || n > 2 {
                    let or2 = if least == 2 { "" } else { " or 2" };
                    self.d.error(e.loc, format!("'{what}' takes {least}{or2} argument(s), got {n}"));
                }
                for i in 0..n {
                    let colour = i == 0 || id == B::Tint;
                    let want = ty(if colour { K::Color } else { K::Real });
                    let got = self.arg_assign(f, e, env, i, &want);
                    self.reject_percent(&e.a[i]);
                    if colour {
                        self.require_arg(f, e, i, &got, &want, &format!("argument {} of '{what}'", i + 1));
                    } else if !type_is_number(&got) && got.kind != K::Unknown {
                        self.d.error(e.a[i].loc, format!("'{what}' needs a number, not {}", type_name(&got)));
                    }
                }
                set(e, ty(K::Color))
            }
            // dTr(source [, disambiguation [, n]]) and dTranslate(context, source [,
            // disambiguation [, n]]) -- the trailing `n` (a %n plural count) is the one
            // argument that is not a string. Both read the active language, so a binding
            // that calls either gets a slot for it -- see language_slot().
            B::DTr | B::DTranslate => {
                let translate = id == B::DTranslate;
                let first_str = if translate { 2 } else { 1 }; // context, then source
                let (least, most) = (first_str, first_str + 2); // + disambiguation + n
                let n = e.a.len();
                if n < least || n > most {
                    self.d.error(e.loc, format!("'{what}' takes {least} to {most} argument(s), got {n}"));
                }
                for i in 0..n.min(most) {
                    let is_count = i == most - 1 && n == most; // the trailing %n
                    let got = self.arg(f, e, env, i, ty(if is_count { K::Int } else { K::String }));
                    self.reject_percent(&e.a[i]);
                    if is_count {
                        if !type_is_number(&got) && got.kind != K::Unknown {
                            self.d.error(e.a[i].loc, format!("'{what}'s plural count needs a number, not {}", type_name(&got)));
                        }
                    } else {
                        self.require_arg(f, e, i, &got, &ty(K::String), &format!("argument {} of '{what}'", i + 1));
                    }
                }
                // A source with { } holes reaches the catalog as the formatted text, which
                // --extract-strings cannot carry (dilc review pass 2, 2026-10-18).
                let src = first_str - 1;
                if src < n && e.a[src].kind == ExprKind::Interp && e.a[src].parts.iter().any(|p| p.is_expr) {
                    self.d.warn(
                        e.a[src].loc,
                        format!("'{what}' over a string with {{ }} holes cannot be translated: the catalog would need the formatted text; translate the pieces or pass the values as arguments"),
                    );
                }
                self.reads_language(env);
                set(e, ty(K::String))
            }
            // Dates. What names a month or a weekday, or writes a date, reads the active
            // language. What reads the clock does not: a binding that says Date.now() is
            // computed when its other inputs change, not every second.
            B::DateNow => {
                // Date.now("Asia/Tokyo"): the wall clock there.
                self.builtin_args(f, e, env, what, 0, 1, &ty(K::String));
                set(e, date)
            }
            B::DateToday | B::DateInvalid => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, date)
            }
            // Date.fromString(text[, pattern]): a pattern's names are the language's.
            B::DateFromString => {
                self.builtin_args(f, e, env, what, 1, 2, &ty(K::String));
                if e.a.len() > 1 {
                    self.reads_language(env);
                }
                set(e, date)
            }
            // Date.fromMSecsSinceEpoch(ms[, zone]): an instant, which a real holds exactly; on
            // the machine's clock or the zone's.
            B::DateFromMs | B::DateFromSecs => {
                self.typed_args(f, e, env, what, 1, &[ty(K::Real), ty(K::String)]);
                set(e, date)
            }
            B::DateLeapYearOf => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                set(e, ty(K::Bool))
            }
            B::DateDaysInYearOf | B::DateWeeksInYearOf => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                set(e, ty(K::Int))
            }
            B::DateDaysInMonthOf => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::Int));
                set(e, ty(K::Int))
            }
            B::DateLocalZone => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::String))
            }
            B::DateZones => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, Type::list_of(ty(K::String)))
            }
            // Date.formatDuration(ms) and Date.formatRelative(-3, "day"): the language's
            // digits and words.
            B::DateFormatDuration => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Real));
                self.reads_language(env);
                set(e, ty(K::String))
            }
            B::DateFormatRelative => {
                self.typed_args(f, e, env, what, 2, &[ty(K::Int), ty(K::String)]);
                self.reads_language(env);
                set(e, ty(K::String))
            }
            B::DateYmd => {
                self.builtin_args(f, e, env, what, 3, 7, &ty(K::Int));
                set(e, date)
            }
            B::DateMonthName | B::DateDayName => {
                self.builtin_args(f, e, env, what, 1, 2, &ty(K::Int));
                self.reads_language(env);
                set(e, ty(K::String))
            }
            B::DateFirstDay => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                self.reads_language(env);
                set(e, ty(K::Int))
            }
            B::LocaleTimeFormat => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                self.reads_language(env);
                set(e, ty(K::String))
            }
            B::FormatDate | B::FormatTime | B::FormatDateTime => {
                let n = e.a.len();
                if n != 2 {
                    self.d.error(e.loc, format!("'{what}' takes 2 argument(s), a date and a format: Locale.LongFormat, Locale.ShortFormat or a pattern such as \"d MMMM yyyy\""));
                }
                for i in 0..n.min(2) {
                    let want = if i == 0 { date.clone() } else { Type::default() };
                    let got = self.arg_assign(f, e, env, i, &want);
                    self.reject_percent(&e.a[i]);
                    if i == 0 {
                        self.require_arg(f, e, 0, &got, &date, &format!("the first argument of '{what}'"));
                    } else if got.kind != K::Int && got.kind != K::String && got.kind != K::Unknown {
                        self.d.error(e.a[1].loc, format!("'{what}' writes a date as Locale.LongFormat, Locale.ShortFormat or a pattern string, not {}", type_name(&got)));
                    }
                }
                self.reads_language(env);
                set(e, ty(K::String))
            }
            B::CalendarDays => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::Int));
                self.reads_language(env);
                let t = Type::list_of(self.struct_named(f, "CalendarDay"));
                set(e, t)
            }
            B::CalendarWeekdays => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                self.reads_language(env);
                let t = Type::list_of(self.struct_named(f, "WeekdayName"));
                set(e, t)
            }
            // A date's own functions, spelled as JavaScript's Date spells them.
            B::DateYear | B::DateMonth | B::DateDay | B::DateWeekday | B::DateHours | B::DateMinutes | B::DateSeconds | B::DateMillis => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Int))
            }
            B::DateIsValid => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Bool))
            }
            B::DateStartOfDay => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, date)
            }
            B::DateAddDays | B::DateAddMonths => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                set(e, date)
            }
            B::DateDaysTo => {
                self.builtin_args(f, e, env, what, 1, 1, &date);
                set(e, ty(K::Int))
            }
            B::DateSameDay => {
                self.builtin_args(f, e, env, what, 1, 1, &date);
                set(e, ty(K::Bool))
            }
            B::DateDayOfYear | B::DateWeekNumber | B::DateWeekYear | B::DateDaysInMonth | B::DateTzOffset | B::DateUtcOffset => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Int))
            }
            B::DateIsLeapYear | B::DateIsDst => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Bool))
            }
            // Milliseconds since the epoch: past an int's 32 bits, exact in a real.
            B::DateGetTime => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Real))
            }
            B::DateZoneId | B::DateToIsoString => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::String))
            }
            B::DateToUtc | B::DateToLocal | B::DateEndOfDay | B::DateStartOfMonth | B::DateEndOfMonth | B::DateStartOfYear | B::DateEndOfYear => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, date)
            }
            // The week starts on the language's first day.
            B::DateStartOfWeek | B::DateEndOfWeek => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                self.reads_language(env);
                set(e, date)
            }
            B::DateToZone | B::DateWithZone => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                set(e, date)
            }
            B::DateAddYears | B::DateWithYear | B::DateWithMonth | B::DateWithDate => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                set(e, date)
            }
            // Elapsed time: a fraction of an hour is fine.
            B::DateAddHours | B::DateAddMinutes | B::DateAddSecs | B::DateAddMSecs => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Real));
                set(e, date)
            }
            B::DateWithTime => {
                self.builtin_args(f, e, env, what, 2, 4, &ty(K::Int));
                set(e, date)
            }
            B::DateMonthsTo | B::DateYearsTo => {
                self.builtin_args(f, e, env, what, 1, 1, &date);
                set(e, ty(K::Int))
            }
            // Seconds can run past an int's range in 68 years; a real holds them.
            B::DateSecsTo | B::DateMSecsTo => {
                self.builtin_args(f, e, env, what, 1, 1, &date);
                set(e, ty(K::Real))
            }
            // "3 days ago": from now, or from the date given. Like Date.now(), a binding that
            // says it is computed when its inputs change, not as the clock moves.
            B::DateToRelative => {
                self.builtin_args(f, e, env, what, 0, 1, &date);
                self.reads_language(env);
                set(e, ty(K::String))
            }

            B::CallLater => self.call_later(f, e, env),

            // The platform, from a handler. A picture or files onto the clipboard, or the
            // picture into a file: each says whether it happened.
            B::ClipboardSetImage | B::ClipboardSaveImage | B::ClipboardSetFiles => {
                let want = if id == B::ClipboardSetFiles { Type::list_of(ty(K::String)) } else { ty(K::String) };
                self.builtin_args(f, e, env, what, 1, 1, &want);
                self.handler_only(e, env, what, "changes");
                set(e, ty(K::Bool))
            }
            // HTML and any MIME type onto the clipboard: from a handler,
            // saying whether it happened.
            B::ClipboardSetHtml | B::ClipboardSetData => {
                if id == B::ClipboardSetHtml {
                    self.builtin_args(f, e, env, what, 1, 2, &ty(K::String));
                } else {
                    self.builtin_args(f, e, env, what, 2, 2, &ty(K::String));
                }
                self.handler_only(e, env, what, "changes");
                set(e, ty(K::Bool))
            }
            // ...and read back: a binding may, and follows the clipboard as Clipboard.text
            // does.
            B::ClipboardHasFormat | B::ClipboardData => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                if let Some(at) = env.slot
                    && env.info
                {
                    for (row, p) in kPlatform.iter().enumerate() {
                        if p.ns == "Clipboard" && p.name == "formats" {
                            let s = self.platform_slot(row as i32);
                            self.slot_mut(at).deps.push(s);
                        }
                    }
                }
                set(e, ty(if id == B::ClipboardHasFormat { K::Bool } else { K::String }))
            }
            B::OpenUrlExternally | B::ClipboardSetText => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                self.handler_only(e, env, what, "changes");
                set(e, ty(if id == B::OpenUrlExternally { K::Bool } else { K::Void }))
            }
            // Immersive fullscreen and keep-awake: also from a handler only, for the same
            // reason -- both reach outside the screen, through dil::platform's host hooks.
            B::PlatformSetFullScreen | B::PlatformSetKeepAwake | B::PlatformSetEdgeToEdge | B::PlatformSetHideNavigationBar => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Bool));
                self.handler_only(e, env, what, "changes");
                set(e, ty(K::Void))
            }
            // ApplicationWindow's topGapColor (application_window.dil): the same, with a colour.
            B::PlatformSetTopGapColor => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Color));
                self.handler_only(e, env, what, "changes");
                set(e, ty(K::Void))
            }
            // A toast: the text, and Toast.Short (the default) or Toast.Long. From a handler,
            // as anything that shows something outside the screen is.
            B::ToastShow => {
                if e.a.is_empty() || e.a.len() > 2 {
                    self.d.error(e.loc, format!("'{what}' takes the text and, if you like, a duration: Toast.show(\"Saved\") or Toast.show(\"Saved\", Toast.Long)"));
                }
                if !e.a.is_empty() {
                    let t = self.check(f, &mut e.a[0], env, ty(K::String));
                    self.require_arg(f, e, 0, &t, &ty(K::String), "the toast's text");
                }
                if e.a.len() > 1 {
                    let t = self.check(f, &mut e.a[1], env, ty(K::Int));
                    self.require_arg(f, e, 1, &t, &ty(K::Int), "the toast's duration");
                }
                self.handler_only(e, env, what, "shows");
                set(e, ty(K::Void))
            }
            // SystemToast.show(text[, SystemToast.Long]): as Toast.show.
            B::SystemToastShow => {
                if e.a.is_empty() || e.a.len() > 2 {
                    self.d.error(
                        e.loc,
                        format!("'{what}' takes the text and, if you like, a duration: SystemToast.show(\"Saved\") or SystemToast.show(\"Saved\", SystemToast.Long)"),
                    );
                }
                if !e.a.is_empty() {
                    let t = self.check(f, &mut e.a[0], env, ty(K::String));
                    self.require_arg(f, e, 0, &t, &ty(K::String), "the toast's text");
                }
                if e.a.len() > 1 {
                    let t = self.check(f, &mut e.a[1], env, ty(K::Int));
                    self.require_arg(f, e, 1, &t, &ty(K::Int), "the toast's duration");
                }
                self.outside_screen(e, env, what, ty(K::Void))
            }
            // Notifications: each reaches outside the screen, so from a
            // handler. show/schedule answer the notification's id.
            B::NotificationShow | B::NotificationSchedule | B::NotificationScheduleIn => {
                let fixed = if id == B::NotificationShow { 2 } else { 3 };
                if e.a.len() < fixed || e.a.len() > fixed + 1 {
                    let m = match id {
                        B::NotificationShow => format!("'{what}' takes a title, a body and, if you like, a payload: Notification.show(\"Done\", \"3 files\", \"open:files\")"),
                        B::NotificationSchedule => format!(
                            "'{what}' takes a title, a body, the moment as a date and, if you like, a payload: Notification.schedule(\"Meeting\", \"Room 4\", Date.ymd(2026, 9, 2, 9, 30))"
                        ),
                        _ => format!("'{what}' takes a title, a body, the delay in milliseconds and, if you like, a payload"),
                    };
                    self.d.error(e.loc, m);
                }
                for i in 0..e.a.len() {
                    // When: a date for schedule(), which says what it is -- an int's 32 bits
                    // hold no moment in milliseconds -- and a delay in milliseconds for
                    // scheduleIn().
                    if i == 2 && id == B::NotificationSchedule {
                        let got = self.check(f, &mut e.a[i], env, date.clone());
                        if type_is_number(&got) {
                            self.d.error(
                                e.a[i].loc,
                                format!(
                                    "'{what}' takes the moment as a date -- Date.now().addDays(1), Date.ymd(2026, 9, 2, 9, 30) -- not as a number of milliseconds, which no DIL number holds exactly; for a delay from now, Notification.scheduleIn(title, body, ms)"
                                ),
                            );
                        } else {
                            self.require_arg(f, e, i, &got, &date, "the moment");
                        }
                        continue;
                    }
                    let number = i == 2 && id != B::NotificationShow;
                    let want = ty(if number { K::Real } else { K::String });
                    let got = self.check(f, &mut e.a[i], env, want.clone());
                    let w = if number {
                        "the delay"
                    } else {
                        match i {
                            0 => "the title",
                            1 => "the body",
                            _ => "the payload",
                        }
                    };
                    self.require_arg(f, e, i, &got, &want, w);
                }
                self.outside_screen(e, env, what, ty(K::Int))
            }
            B::NotificationCancel => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                self.outside_screen(e, env, what, ty(K::Void))
            }
            B::NotificationCancelAll | B::NotificationRequestPermission => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                self.outside_screen(e, env, what, ty(K::Void))
            }
            // Background work: the task's name, its data, and the delay or the period in
            // milliseconds. Answers whether it was scheduled.
            B::WorkSchedule | B::WorkSchedulePeriodic => {
                if e.a.len() < 2 || e.a.len() > 3 {
                    let when = if id == B::WorkSchedule { "a delay" } else { "a period" };
                    self.d.error(e.loc, format!("'{what}' takes the task's name, its data and {when} in milliseconds"));
                }
                for i in 0..e.a.len() {
                    let want = ty(if i == 2 { K::Real } else { K::String });
                    let got = self.check(f, &mut e.a[i], env, want.clone());
                    let w = match i {
                        0 => "the task's name",
                        1 => "the task's data",
                        _ => "the time",
                    };
                    self.require_arg(f, e, i, &got, &want, w);
                }
                self.outside_screen(e, env, what, ty(K::Bool))
            }
            B::WorkCancel => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                self.outside_screen(e, env, what, ty(K::Void))
            }
            // The taskbar's progress bar: an optional Window last (none is the app's own), a
            // percentage first for set(). available() is a fact of the platform, fine in a
            // binding.
            B::TaskbarAvailable => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Bool))
            }
            B::TaskbarStart | B::TaskbarPause | B::TaskbarError | B::TaskbarEnd => {
                self.typed_args(f, e, env, what, 0, &[window_type()]);
                self.outside_screen(e, env, what, ty(K::Void))
            }
            B::TaskbarSet => {
                if e.a.is_empty() {
                    self.d.error(
                        e.loc,
                        format!("'{what}' takes the percentage, 0 to 100, and if you like a Window: Dil.taskbarProgress.set(40) or Dil.taskbarProgress.set(40, toolWindow)"),
                    );
                }
                self.typed_args(f, e, env, what, 1, &[ty(K::Real), window_type()]);
                self.outside_screen(e, env, what, ty(K::Void))
            }
            // A download: the URL, where it goes, and a title for its notification. Answers
            // its id, 0 when it could not be started.
            B::WorkDownload | B::WorkSystemDownload => {
                self.builtin_args(f, e, env, what, 2, 3, &ty(K::String));
                self.outside_screen(e, env, what, ty(K::Int))
            }
            B::WorkCancelDownload => {
                if e.a.len() != 1 {
                    self.d.error(e.loc, format!("'{what}' takes the id Work.download() answered"));
                }
                for i in 0..e.a.len() {
                    let got = self.check(f, &mut e.a[i], env, ty(K::Int));
                    if got.kind == K::Real {
                        self.d.error(e.a[i].loc, format!("'{what}' takes the id as the int Work.download() answers; keep it in an int property or local"));
                    } else {
                        self.require_arg(f, e, i, &got, &ty(K::Int), "the download's id");
                    }
                }
                self.outside_screen(e, env, what, ty(K::Void))
            }
            // A haptic pulse, in milliseconds (dil::platform::vibrate clamps it): from a
            // handler, for the same reason.
            B::PlatformVibrate => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                self.handler_only(e, env, what, "changes");
                set(e, ty(K::Void))
            }
            // Whether a runtime permission is granted: a read, so it may sit in a binding,
            // which then depends on the permissions' version counter the way `16sp` depends
            // on the font scale's.
            B::PlatformHasPermission => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                let pp = permission_prop();
                if env.comp.is_none()
                    && let Some(pr) = env.platform_reads
                    && pp >= 0
                {
                    note_platform_read(&mut self.scratch.int_lists[pr], pp);
                } else if let Some(at) = env.slot
                    && env.info
                    && pp >= 0
                {
                    let s = self.platform_slot(pp);
                    self.slot_mut(at).deps.push(s);
                }
                set(e, ty(K::Bool))
            }
            // Asking for one or more: the system may show its dialog, so from a handler only.
            // The answer is hasPermission() changing.
            B::PlatformRequestPermission => {
                self.builtin_args(f, e, env, what, 1, 8, &ty(K::String));
                self.handler_only(e, env, what, "shows");
                set(e, ty(K::Void))
            }

            B::ToUpperCase | B::ToLowerCase | B::Trim | B::TrimStart | B::TrimEnd => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::String))
            }
            B::StartsWith | B::EndsWith | B::Includes | B::EqualsIgnoreCase => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                set(e, ty(K::Bool))
            }
            // slice() is the whole string, as in JavaScript.
            B::Slice => {
                self.builtin_args(f, e, env, what, 0, 2, &ty(K::Int));
                set(e, ty(K::String))
            }
            B::Arg => {
                // Any printable value, as interpolation takes.
                self.builtin_args(f, e, env, what, 1, 1, &Type::default());
                for a in &e.a {
                    if matches!(a.ty.kind, K::Struct | K::List | K::Map | K::Handle | K::Element | K::Native | K::Model | K::Tree | K::Table | K::Void) {
                        self.d.error(a.loc, format!("'arg' takes a value that can be written out, not {}", type_name(&a.ty)));
                    }
                }
                set(e, ty(K::String))
            }
            B::Substring => {
                self.builtin_args(f, e, env, what, 1, 2, &ty(K::Int));
                set(e, ty(K::String))
            }
            B::CharAt | B::At | B::Repeat => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                set(e, ty(K::String))
            }
            B::CodePointAt => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                set(e, ty(K::Int))
            }
            B::IndexOf | B::LastIndexOf => {
                self.typed_args(f, e, env, what, 1, &[ty(K::String), ty(K::Int)]);
                set(e, ty(K::Int))
            }
            B::PadStart | B::PadEnd => {
                self.typed_args(f, e, env, what, 1, &[ty(K::Int), ty(K::String)]);
                set(e, ty(K::String))
            }
            B::CompareIgnoreCase => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                set(e, ty(K::Int))
            }
            // localeCompare(other, locale, options): the active language's collation unless
            // a locale is given, so a binding using one depends on the language.
            B::LocaleCompare => {
                self.builtin_args(f, e, env, what, 1, 3, &ty(K::String));
                self.reads_language(env);
                set(e, ty(K::Int))
            }
            // normalize(form): NFC (the default) or NFD. The compatibility forms are not in
            // DIL, and a literal naming one says so here.
            B::Normalize => {
                self.builtin_args(f, e, env, what, 0, 1, &ty(K::String));
                if let Some(a) = e.a.first()
                    && a.kind == ExprKind::StringLit
                {
                    let fm = &a.text;
                    if fm == "NFKC" || fm == "NFKD" {
                        self.d.error(a.loc, format!("'{fm}' is not in DIL: normalize() takes \"NFC\" (the default) or \"NFD\""));
                    } else if fm != "NFC" && fm != "NFD" {
                        self.d.error(a.loc, format!("normalize() takes \"NFC\" or \"NFD\", not \"{fm}\""));
                    }
                }
                set(e, ty(K::String))
            }
            // toLocaleUpperCase(locale) / toLocaleLowerCase(locale): the active language's
            // rules (Turkish i, Lithuanian dot) unless one is given.
            B::ToLocaleUpperCase | B::ToLocaleLowerCase => {
                self.builtin_args(f, e, env, what, 0, 1, &ty(K::String));
                self.reads_language(env);
                set(e, ty(K::String))
            }
            // Read with the active language's decimal separator, so a binding using one
            // depends on the language as toLocaleString() does.
            B::ToFloat | B::IsFloat => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                self.reads_language(env);
                set(e, ty(if id == B::ToFloat { K::Real } else { K::Bool }))
            }
            B::ToInt | B::IsInt => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(if id == B::ToInt { K::Int } else { K::Bool }))
            }
            // parseInt(s, radix) and parseFloat(s), lowered here with `s` as the object.
            // JavaScript's '.' whatever the language, so no language dep.
            B::ParseInt => {
                self.builtin_args(f, e, env, what, 0, 1, &ty(K::Int));
                set(e, ty(K::Int))
            }
            B::ParseFloat => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Real))
            }
            // A string or a regexp to look for.
            B::Split => {
                self.pattern_arg(f, e, env, what, true);
                self.typed_rest(f, e, env, what, 1, 2, &[ty(K::Int)], 1);
                set(e, Type::list_of(ty(K::String)))
            }
            B::Replace | B::ReplaceAll => {
                self.pattern_arg(f, e, env, what, true);
                self.typed_rest(f, e, env, what, 2, 2, &[ty(K::String)], 1);
                set(e, ty(K::String))
            }
            B::Match | B::Search => {
                self.pattern_arg(f, e, env, what, false);
                if e.a.len() != 1 {
                    self.d.error(e.loc, format!("'{what}' takes 1 argument, a regexp"));
                }
                set(e, if id == B::Match { Type::list_of(ty(K::String)) } else { ty(K::Int) })
            }
            B::Join => {
                self.builtin_args(f, e, env, what, 0, 1, &ty(K::String));
                let el = e.object.as_deref().and_then(|o| o.ty.elem.as_deref()).cloned().unwrap_or_default();
                if matches!(el.kind, K::Struct | K::List | K::Handle | K::Model) {
                    self.d.error(e.loc, format!("'join' writes out a list of values; a list of {} has none to write -- join one of its fields", type_name(&el)));
                }
                set(e, ty(K::String))
            }
            B::FromCodePoint => {
                self.builtin_args(f, e, env, what, 1, 64, &ty(K::Int));
                set(e, ty(K::String))
            }
            B::StandardLocations => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                set(e, Type::list_of(ty(K::String)))
            }
            B::ConsoleLog => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                // In a function it is an effect like an assignment: the function is then one
                // a binding may not call (wrote()), and a handler may.
                if env.fn_ >= 0 {
                    self.wrote(env, &format!("writes to the log ('{what}')"));
                } else if env.slot.is_some() {
                    self.d.error(e.loc, format!("'{what}' writes to the log, so it belongs in a handler rather than a binding"));
                }
                set(e, ty(K::Void))
            }
            B::ListConcat => {
                let lt = e.object.as_deref().map(|o| o.ty.clone()).unwrap_or_default();
                self.builtin_args(f, e, env, what, 1, 1, &lt);
                set(e, lt)
            }
            B::ListIndexOf | B::ListIncludes => {
                let el = e.object.as_deref().and_then(|o| o.ty.elem.as_deref()).cloned().unwrap_or_default();
                if matches!(el.kind, K::Struct | K::List | K::Model | K::Handle) {
                    self.d.error(e.loc, format!("'{what}' searches a list of values; a list of {} is searched by a loop over it", type_name(&el)));
                    self.check_args(f, e, env, None);
                } else {
                    self.builtin_args(f, e, env, what, 1, 1, &el);
                }
                set(e, ty(if id == B::ListIndexOf { K::Int } else { K::Bool }))
            }
            B::MapContains => {
                let key = e.object.as_deref().and_then(|o| o.ty.key.as_deref()).cloned().unwrap_or_default();
                self.builtin_args(f, e, env, what, 1, 1, &key);
                set(e, ty(K::Bool))
            }
            B::MapKeys => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                let k = e.object.as_deref().and_then(|o| o.ty.key.as_deref()).cloned().unwrap_or_default();
                set(e, Type::list_of(k))
            }
            B::EncodeUriComponent | B::DecodeUriComponent | B::Btoa | B::Atob => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                set(e, ty(K::String))
            }
            // RegExp("[0-9]+", "g") with both written out is a literal and compiled like one.
            // Anything else is parsed on the device, which only an app built with REGEX can
            // do.
            B::RegExp => {
                self.builtin_args(f, e, env, what, 1, 2, &ty(K::String));
                let literal = !e.a.is_empty() && plain_string(&e.a[0]) && (e.a.len() < 2 || plain_string(&e.a[1]));
                if literal && e.a.len() <= 2 {
                    let (p, fl) = (e.a[0].text.clone(), e.a.get(1).map(|x| x.text.clone()).unwrap_or_default());
                    e.regex = self.regex_literal(f, e.loc, &p, &fl);
                } else if !self.opt.regex_runtime {
                    self.d.error(
                        e.loc,
                        "RegExp() with a pattern made while running needs the regular expression engine on the device: build the app with the REGEX keyword, dil_android_app(... REGEX). A pattern written out, /.../ or RegExp(\"...\"), needs no engine",
                    );
                }
                let t = self.regexp_type(f, e.regex);
                set(e, t)
            }
            B::RegexTest | B::RegexExec => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                self.stateful_call(f, e, env, what);
                if id == B::RegexTest {
                    return set(e, ty(K::Bool));
                }
                let t = match e.object.as_deref() {
                    Some(o) => self.match_type_for(f, &o.ty),
                    None => self.struct_named(f, "RegexMatch"),
                };
                set(e, t)
            }
            // s.matchAll(re): every match. JavaScript refuses a regexp without g.
            B::MatchAll => {
                self.pattern_arg(f, e, env, what, false);
                if e.a.len() != 1 {
                    self.d.error(e.loc, format!("'{what}' takes 1 argument, a regexp"));
                }
                let lit = e.a.first().map_or(-1, |a| a.regex);
                if lit >= 0 && f.regexes[lit as usize].bits & rdil_regex::flag::GLOBAL as u32 == 0 {
                    let src = f.regexes[lit as usize].source.clone();
                    self.d.error(e.a[0].loc, format!("matchAll takes a regexp with the g flag, as JavaScript's does: /{src}/g"));
                }
                let m = match e.a.first() {
                    None => self.struct_named(f, "RegexMatch"),
                    Some(a) => self.match_type_for(f, &a.ty),
                };
                set(e, Type::list_of(m))
            }
            B::RegexGroup => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                set(e, ty(K::String))
            }
            // n.toString(), and an int's toString(16).
            B::NumberToString => {
                self.builtin_args(f, e, env, what, 0, 1, &ty(K::Int));
                if !e.a.is_empty() && e.object.as_deref().is_some_and(|o| o.ty.kind != K::Int) {
                    self.d.error(e.loc, "toString(radix) writes an int in another base; a real is written with toString() or toFixed(digits)");
                }
                set(e, ty(K::String))
            }
            // toFixed() is no digits after the point, as in JavaScript.
            B::ToFixed => {
                self.builtin_args(f, e, env, what, 0, 1, &ty(K::Int));
                set(e, ty(K::String))
            }
            // Locale-aware grouping and decimal separator, from the active language. With
            // arguments it is Number.toLocaleString(locale, format, precision).
            B::ToLocaleString => {
                if e.a.is_empty() {
                    self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                } else {
                    self.typed_args(f, e, env, what, 1, &[ty(K::String), ty(K::String), ty(K::Int)]);
                }
                self.reads_language(env);
                set(e, ty(K::String))
            }
            // Dil.locale(name): the Locale named, as its name ("de" -> "de_DE"); Dil.locale()
            // the active language's.
            B::MakeLocale => {
                self.typed_args(f, e, env, what, 0, &[ty(K::String)]);
                if e.a.is_empty() {
                    self.reads_language(env);
                }
                set(e, ty(K::String))
            }
            // Dil.locale(name).monthName(month, Locale.LongFormat) and its kin.
            B::LocaleMonthName | B::LocaleStandaloneMonthName | B::LocaleDayName | B::LocaleStandaloneDayName => {
                self.typed_args(f, e, env, what, 1, &[ty(K::Int), ty(K::Int)]);
                self.reads_language(env);
                set(e, ty(K::String))
            }
            _ => self.testcase_builtin(f, e, env, id, what),
        }
    }

    /// builtin_call()'s TestCase built-ins: verify, compare,
    /// skip, fail and expectFail map straight onto the test runtime's own checks; the rest
    /// are the harness's actions.
    fn testcase_builtin(&mut self, f: &mut File, e: &mut Expr, env: &mut Env, id: Builtin, what: &str) -> Type {
        use Builtin as B;
        use TypeKind as K;
        let void = |e: &mut Expr| set(e, ty(K::Void));
        match id {
            B::TcVerify => {
                let n = e.a.len();
                if !(1..=2).contains(&n) {
                    self.d.error(e.loc, format!("'verify' takes 1 or 2 argument(s) -- a condition and, optionally, a message -- got {n}"));
                }
                if n >= 1 {
                    self.arg(f, e, env, 0, ty(K::Bool));
                }
                if n >= 2 {
                    let got = self.arg(f, e, env, 1, ty(K::String));
                    self.require_arg(f, e, 1, &got, &ty(K::String), "'verify''s message");
                }
                void(e)
            }
            B::TcCompare => {
                self.builtin_args(f, e, env, what, 2, 2, &Type::default());
                void(e)
            }
            B::TcSkip | B::TcFail => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                void(e)
            }
            B::TcExpectFail => {
                self.builtin_args(f, e, env, what, 2, 2, &ty(K::String));
                void(e)
            }
            B::TcTryVerify => {
                let n = e.a.len();
                if !(1..=2).contains(&n) {
                    self.d.error(e.loc, format!("'tryVerify' takes 1 or 2 argument(s) -- a condition and, optionally, a timeout in ms -- got {n}"));
                }
                if n >= 1 {
                    self.arg(f, e, env, 0, ty(K::Bool));
                }
                if n >= 2 {
                    let got = self.arg(f, e, env, 1, ty(K::Int));
                    self.require_arg(f, e, 1, &got, &ty(K::Int), "'tryVerify''s timeout");
                }
                void(e)
            }
            B::TcTryCompare => {
                let n = e.a.len();
                if !(2..=3).contains(&n) {
                    self.d.error(e.loc, format!("'tryCompare' takes 2 or 3 argument(s) -- two values and, optionally, a timeout in ms -- got {n}"));
                }
                if n >= 1 {
                    self.arg(f, e, env, 0, Type::default());
                }
                if n >= 2 {
                    self.arg(f, e, env, 1, Type::default());
                }
                if n >= 3 {
                    let got = self.arg(f, e, env, 2, ty(K::Int));
                    self.require_arg(f, e, 2, &got, &ty(K::Int), "'tryCompare''s timeout");
                }
                void(e)
            }
            B::TcWait => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::Int));
                void(e)
            }
            B::TcTap => {
                let n = e.a.len();
                if n >= 1 {
                    self.test_target(f, &mut e.a[0], env);
                }
                match n {
                    1 => {
                        self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                    }
                    2 => {
                        self.builtin_args(f, e, env, what, 2, 2, &ty(K::Real));
                    }
                    _ => self.d.error(e.loc, "'tap' takes a selector, as in tap(\"#save\"), or a position, as in tap(x, y)"),
                }
                void(e)
            }
            B::TcLongPress => {
                let n = e.a.len();
                if n >= 1 {
                    self.test_target(f, &mut e.a[0], env);
                }
                if !(1..=2).contains(&n) {
                    self.d.error(e.loc, "'longPress' takes a selector and, optionally, a duration in ms");
                }
                if n >= 1 {
                    let got = self.arg(f, e, env, 0, ty(K::String));
                    self.require_arg(f, e, 0, &got, &ty(K::String), "'longPress''s selector");
                }
                if n >= 2 {
                    let got = self.arg(f, e, env, 1, ty(K::Int));
                    self.require_arg(f, e, 1, &got, &ty(K::Int), "'longPress''s duration");
                }
                void(e)
            }
            B::TcDoubleTap => {
                if !e.a.is_empty() {
                    self.test_target(f, &mut e.a[0], env);
                }
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                void(e)
            }
            B::TcSwipe => {
                let n = e.a.len();
                if n >= 1 {
                    self.test_target(f, &mut e.a[0], env);
                }
                if !(3..=4).contains(&n) {
                    self.d.error(e.loc, "'swipe' takes a selector, a distance (dx, dy) and, optionally, a duration in ms, as in swipe(\"#list\", 0, -600, 250)");
                }
                if n >= 1 {
                    let got = self.arg(f, e, env, 0, ty(K::String));
                    self.require_arg(f, e, 0, &got, &ty(K::String), "'swipe''s selector");
                }
                for i in 1..n.min(3) {
                    let got = self.arg(f, e, env, i, ty(K::Real));
                    self.require_arg(f, e, i, &got, &ty(K::Real), "'swipe''s distance");
                }
                if n >= 4 {
                    let got = self.arg(f, e, env, 3, ty(K::Int));
                    self.require_arg(f, e, 3, &got, &ty(K::Int), "'swipe''s duration");
                }
                void(e)
            }
            B::TcKeyClick => {
                let n = e.a.len();
                if !(1..=2).contains(&n) {
                    self.d.error(e.loc, "'keyClick' takes a key code and, optionally, modifiers, as in keyClick(Dil.Key_Enter)");
                }
                for i in 0..n.min(2) {
                    let got = self.arg(f, e, env, i, ty(K::Int));
                    self.require_arg(f, e, i, &got, &ty(K::Int), "an argument of 'keyClick'");
                }
                void(e)
            }
            B::TcType => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                void(e)
            }
            B::TcBack => {
                self.builtin_args(f, e, env, what, 0, 0, &Type::default());
                set(e, ty(K::Bool))
            }
            B::TcFuzzyCompare => {
                self.builtin_args(f, e, env, what, 3, 3, &ty(K::Real));
                void(e)
            }
            B::TcIgnoreWarning => {
                self.builtin_args(f, e, env, what, 1, 1, &ty(K::String));
                void(e)
            }
            // The test action's: (target, x, y, button, modifiers, delay), x/y from the
            // target's top-left in dp, its middle when left out.
            B::TcMouseClick | B::TcMousePress | B::TcMouseRelease | B::TcMouseDoubleClick => {
                self.target_args(f, e, env, what, 1, &[ty(K::Real), ty(K::Real), ty(K::Int), ty(K::Int), ty(K::Int)]);
                void(e)
            }
            // (target, x, y, delay, buttons)
            B::TcMouseMove => {
                self.target_args(f, e, env, what, 1, &[ty(K::Real), ty(K::Real), ty(K::Int), ty(K::Int)]);
                void(e)
            }
            // (target, x, y, dx, dy, button, modifiers, delay); the wheel's the same shape
            B::TcMouseDrag | B::TcMouseWheel => {
                self.target_args(f, e, env, what, 5, &[ty(K::Real), ty(K::Real), ty(K::Real), ty(K::Real), ty(K::Int), ty(K::Int), ty(K::Int)]);
                void(e)
            }
            B::TcKeyPress | B::TcKeyRelease => {
                if e.a.first().is_some_and(|a| a.kind == ExprKind::StringLit) {
                    self.d.error(e.a[0].loc, format!("'{what}' takes a key code, as in Dil.Key_A; type(\"a\") types text"));
                }
                self.builtin_args(f, e, env, what, 1, 3, &ty(K::Int));
                void(e)
            }
            // keySequence("Ctrl+K, Ctrl+C") or keySequence(StandardKey.Copy): read here as a
            // Shortcut's sequence is, and handed to the harness encoded.
            B::TcKeySequence => {
                if e.a.len() != 1 {
                    self.d.error(e.loc, "'keySequence' takes one key sequence, as in keySequence(\"Ctrl+S\")");
                    return void(e);
                }
                let mut tmp = Assignment::default();
                self.sequence_item(&mut tmp, &e.a[0]);
                let mut enc = tmp.literal.clone();
                if let Some(semi) = enc.find(';') {
                    enc.truncate(semi); // a StandardKey's first binding
                }
                let mut lit = Expr::new(ExprKind::StringLit, e.a[0].loc);
                lit.text = enc;
                lit.ty = ty(K::String);
                e.a[0] = lit;
                void(e)
            }
            // touchEvent(target): what press/move/release/commit are chained on
            // (testcase_special() checks the chain).
            B::TcTouchEvent => {
                if !e.a.is_empty() {
                    self.test_target(f, &mut e.a[0], env);
                    self.builtin_args(f, e, env, what, 0, 1, &ty(K::String));
                }
                void(e)
            }
            _ => set(e, Type::default()),
        }
    }
}
