//! rdil_ui::json_struct (DIL's dil_json_struct.h): a .dil struct, and one of the app's own
//! Rust, to JSON and back by their fields' names. DIL's
//! tests/runtime-json-struct/json_struct_test.cpp.

use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_runtime_json_struct::Server;
use rdil_test_runtime_json_struct::json_struct_probe::{Contact, Relation, Phone};
use rdil_ui::json_struct;
use rdil_ui::values::Color;

fn ada() -> Contact {
    let home = Phone { label: "home".to_string(), number: "555-0100".to_string() };
    let work = Phone { label: "work".to_string(), number: "555-0199".to_string() };
    Contact {
        name: "Ada \"the first\"".to_string(),
        age: 36,
        score: 9.5,
        starred: true,
        kind: Relation::Work,
        tint: Color::rgba(0x11, 0x22, 0x33, 0xFF),
        tags: vec!["math".to_string(), "engines".to_string()],
        phones: vec![home, work.clone()],
        main: work,
        flags: vec![true, false, true],
        kinds: vec![Relation::Friend, Relation::Other],
    }
}

fn parsed(text: &str) -> rdil_json::Value {
    rdil_json::parse(text).expect("the test's own JSON")
}

rdil_test!(JsonStruct, written_by_field_name_in_order, {
    let p = Phone { label: "home".to_string(), number: "555".to_string() };
    compare!(json_struct::write(&p).dump(), "{\"label\":\"home\",\"number\":\"555\"}");

    let j = json_struct::write(&ada());
    compare!(j.get("name").str(), "Ada \"the first\"");
    verify!(j.get("age").is_int());
    compare!(j.get("age").to_int(0), 36);
    verify!(j.get("score").is_double());
    compare!(j.get("score").to_double(0.0), 9.5);
    verify!(j.get("starred").is_bool() && j.get("starred").to_bool(false));
    compare!(j.get("kind").str(), "Work"); // an enum: its name
    compare!(j.get("tint").str(), "#ff112233"); // a colour: alpha first
    compare!(j.get("tags").dump(), "[\"math\",\"engines\"]");
    compare!(j.get("phones").size(), 2);
    compare!(j.get("phones").at(1).get("number").str(), "555-0199");
    compare!(j.get("main").get("label").str(), "work");
    compare!(j.get("flags").dump(), "[true,false,true]");
    compare!(j.get("kinds").dump(), "[\"Friend\",\"Other\"]");
    compare!(j.members()[0].0.as_str(), "name"); // the struct's order
    compare!(j.members().len(), 11);
});

rdil_test!(JsonStruct, there_and_back, {
    let was = ada();
    let j = parsed(&json_struct::write(&was).dump());
    let mut back = Contact::default();
    verify!(json_struct::read(&j, &mut back));
    verify!(back == was);

    // A list of structs is an array, and reads back as one.
    let all = vec![was, Contact::default()];
    let arr = parsed(&json_struct::write(&all).dump_indented(2));
    verify!(arr.is_array());
    let mut again = vec![Contact::default(), Contact::default(), Contact::default()];
    verify!(json_struct::read(&arr, &mut again)); // replaced, not added to
    verify!(again == all);
});

rdil_test!(JsonStruct, what_is_missing_keeps_what_it_had, {
    let j = parsed("{\"age\": 40, \"tags\": [\"new\"], \"unknown\": 1, \"score\": null}");
    let mut c = ada();
    verify!(json_struct::read(&j, &mut c));
    compare!(c.age, 40);
    compare!(c.name.as_str(), "Ada \"the first\""); // not in the JSON: as it was
    compare!(c.score, 9.5); // null: as it was
    compare!(c.tags.len(), 1); // a list is replaced
    compare!(c.phones.len(), 2);

    let mut fresh = Contact::default(); // into a fresh one: the defaults
    verify!(json_struct::read(&j, &mut fresh));
    compare!(fresh.age, 40);
    verify!(fresh.name.is_empty());
});

rdil_test!(JsonStruct, what_is_wrong_is_said_and_the_rest_still_read, {
    let j = parsed(
        "{\"name\": 7, \"age\": \"old\", \"kind\": \"Enemy\", \"starred\": 1, \"score\": 3, \"tint\": \"nonsense!\", \"phones\": [{\"label\": \"a\"}, 5], \"main\": []}",
    );
    let mut c = ada();
    verify!(!json_struct::read(&j, &mut c));
    compare!(c.name.as_str(), "Ada \"the first\""); // a number is no string
    compare!(c.age, 36); // nor a string a number
    verify!(c.kind == Relation::Work); // no such name
    verify!(c.starred); // 1 for true is a thing that happens
    compare!(c.score, 3.0); // a whole number is a real
    compare!(c.phones.len(), 2);
    compare!(c.phones[0].label.as_str(), "a");
    verify!(c.phones[1].label.is_empty()); // the 5: an empty one in its place
    compare!(c.main.label.as_str(), "work"); // an array is no object

    let mut d = Contact::default();
    verify!(!json_struct::read(&rdil_json::Value::from("text"), &mut d)); // not an object at all
    let mut list = vec![Phone::default()];
    verify!(!json_struct::read(&j, &mut list)); // not an array
    compare!(list.len(), 1);
});

rdil_test!(JsonStruct, an_enum_by_name_or_number, {
    let mut k = Relation::Friend;
    verify!(json_struct::read(&rdil_json::Value::from("Other"), &mut k));
    verify!(k == Relation::Other);
    verify!(json_struct::read(&rdil_json::Value::from(1), &mut k));
    verify!(k == Relation::Work);
    verify!(!json_struct::read(&rdil_json::Value::from(7), &mut k)); // no value has that number
    verify!(!json_struct::read(&rdil_json::Value::from(1.5), &mut k));
    verify!(!json_struct::read(&rdil_json::Value::from(true), &mut k));
    verify!(k == Relation::Work);
});

rdil_test!(JsonStruct, numbers_stop_at_the_fields_ends, {
    let mut small = 0i32;
    verify!(json_struct::read(&rdil_json::Value::from(99_999_999_999i64), &mut small));
    compare!(small, i32::MAX);
    verify!(json_struct::read(&rdil_json::Value::from(-99_999_999_999i64), &mut small));
    compare!(small, i32::MIN);
    let mut unsigned = 5u32;
    verify!(json_struct::read(&rdil_json::Value::from(-1), &mut unsigned));
    compare!(unsigned, 0);
});

rdil_test!(JsonStruct, a_struct_of_the_apps_own, {
    let mut s = Server { host: "example.org".to_string(), port: 8443, seen: u64::MAX, load: 0.25, scratch: 9, ..Server::default() };
    s.limits.insert("burst".to_string(), 5);
    s.limits.insert("rate".to_string(), 60);
    let j = json_struct::write(&s);
    compare!(j.get("tcpPort").to_int(0), 8443); // under the name given
    verify!(!j.has("port") && !j.has("scratch"));
    compare!(j.get("load").to_double(0.0), 0.25);
    compare!(j.get("limits").dump(), "{\"burst\":5,\"rate\":60}");
    verify!(j.get("seen").is_double()); // past i64: as the parser reads one

    let parsed = parsed("{\"host\":\"h\",\"tcpPort\":1,\"load\":2,\"limits\":{\"a\":1,\"b\":\"x\"}}");
    let mut back = Server { scratch: 9, ..Server::default() };
    verify!(!json_struct::read(&parsed, &mut back)); // limits.b is no number
    compare!(back.host.as_str(), "h");
    compare!(back.port, 1);
    compare!(back.load, 2.0);
    compare!(back.limits.len(), 2);
    compare!(back.limits["a"], 1);
    compare!(back.limits["b"], 0);
    compare!(back.scratch, 9);
});

rdil_test_main!();
