//! `global X reflect`: `X::PROPS`, `X::dil_prop()` and `X::dil_set_prop()` hand Rust the
//! global's property table -- the shape the preview's panel uses -- in every build. Each get
//! and set goes through the generated getter and setter, so a set is a real write: what
//! reads the property is worked out again. A struct reads by field name and an enum by name
//! (D83). DIL's tests/lang-global-reflect/global_reflect_test.cpp; `the same table every
//! time` is a `const` here.

use rdil_test::screen::Screen;
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_lang_global_reflect::reflect_probe::{Cfg, IntSetting, ReflectProbe, Side};
use rdil_ui::reflect::{Value, ValueType};

type S = Screen<ReflectProbe>;

fn screen() -> S {
    let mut s: S = Screen::with(Default::default());
    s.frame();
    s
}

fn read<R>(s: &mut S, f: impl FnOnce(&ReflectProbe) -> R) -> R {
    let mut out = None;
    s.call_with(|p, _, _| out = Some(f(p)));
    out.unwrap()
}

rdil_test!(GlobalReflect, lists_every_property_in_order, {
    let names: Vec<&str> = Cfg::PROPS.iter().map(|p| p.name).collect();
    compare!(names, vec!["delay", "side", "shown", "longDelay"]);
    verify!(Cfg::PROPS[0].ty == ValueType::Struct);
    verify!(Cfg::PROPS[1].ty == ValueType::Enum);
    verify!(Cfg::PROPS[2].ty == ValueType::Bool);
});

rdil_test!(GlobalReflect, a_struct_reads_by_field_name, {
    let mut s = screen();
    let v = Cfg::dil_prop(s.cx(), "delay").unwrap();
    compare!(v.field("key").map(|k| k.as_string().to_string()), Some("delay".to_string()));
    compare!(v.field("max").map(|k| k.as_int()), Some(2000));
    compare!(v.field("value").map(|k| k.as_int()), Some(300));
    verify!(v.field("nope").is_none());
});

rdil_test!(GlobalReflect, a_set_is_a_real_write, {
    let mut s = screen();
    compare!(read(&mut s, |p| p.delay_now()), 300);
    verify!(!read(&mut s, |p| p.long_now()));

    let before = Cfg::delay_version(s.cx());
    let mut v = Cfg::dil_prop(s.cx(), "delay").unwrap();
    *v.field_mut("value").unwrap() = Value::Int(1500);
    verify!(Cfg::dil_set_prop(s.cx(), "delay", &v));

    compare!(Cfg::delay(s.cx()).value, 1500);
    compare!(Cfg::delay(s.cx()).max, 2000); // the other fields as they were
    verify!(Cfg::delay_version(s.cx()) != before);
    s.frame();
    compare!(read(&mut s, |p| p.delay_now()), 1500);
    verify!(read(&mut s, |p| p.long_now())); // the derived one followed

    // The same value again is no change.
    let after = Cfg::delay_version(s.cx());
    let same = Cfg::dil_prop(s.cx(), "delay").unwrap();
    Cfg::dil_set_prop(s.cx(), "delay", &same);
    compare!(Cfg::delay_version(s.cx()), after);

    Cfg::set_delay(s.cx(), IntSetting { key: "delay".into(), value: 300, def: 300, min: 0, max: 2000 });
});

rdil_test!(GlobalReflect, an_enum_travels_by_name, {
    let mut s = screen();
    let v = Cfg::dil_prop(s.cx(), "side").unwrap();
    compare!(v.enum_name(), "Bottom");
    verify!(Cfg::dil_set_prop(s.cx(), "side", &Value::Enum { name: "Left", value: 2 }));
    verify!(Cfg::side(s.cx()) == Side::Left);
    // a name alone, as a panel's text field would hand it back
    verify!(Cfg::dil_set_prop(s.cx(), "side", &Value::String("Top".into())));
    verify!(Cfg::side(s.cx()) == Side::Top);
});

rdil_test!(GlobalReflect, a_derived_property_has_no_setter, {
    let mut s = screen();
    let p = Cfg::PROPS.iter().find(|p| p.name == "longDelay").unwrap();
    verify!(!p.settable);
    verify!(!Cfg::dil_set_prop(s.cx(), "longDelay", &Value::Bool(true)));
    verify!(!Cfg::dil_prop(s.cx(), "longDelay").unwrap().as_bool());
});

rdil_test_main!();
