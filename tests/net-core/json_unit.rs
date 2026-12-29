//! DIL's tests/net-core/json_unit_dtest.cpp: rdil-json's value, parser and printer, and
//! the bridge from a response.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-core/json_unit

use rdil_json::{self as json, Options, Value};
use rdil_test::{expect2, rdil_test, rdil_test_main, skip};

fn check(cond: bool, what: &str) {
    expect2!(cond, what);
}

fn check_str(got: &str, want: &str, what: &str) {
    expect2!(got == want, format!("{what} -- got '{got}', want '{want}'"));
}

fn check_int(got: i64, want: i64, what: &str) {
    expect2!(got == want, format!("{what} -- got {got}, want {want}"));
}

fn ok_parse_with(text: &[u8], what: &str, o: Options) -> Value {
    match json::parse_with(text, o) {
        Ok(v) => v,
        Err(e) => {
            check(false, &format!("{what} -- {}", e.summary()));
            Value::Null
        }
    }
}

fn ok_parse(text: &str, what: &str) -> Value {
    ok_parse_with(text.as_bytes(), what, Options::default())
}

fn bad_parse_with(text: &[u8], what: &str, o: Options) -> json::Error {
    match json::parse_with(text, o) {
        Ok(_) => {
            check(false, &format!("{what} -- it parsed"));
            json::Error { line: 0, column: 0, offset: 0, message: "" }
        }
        Err(e) => {
            if e.message.is_empty() {
                check(false, &format!("{what} -- it failed with no message"));
            }
            e
        }
    }
}

fn bad_parse(text: &[u8], what: &str) -> json::Error {
    bad_parse_with(text, what, Options::default())
}

rdil_test!(Json, types, {
    let v = ok_parse("{\"n\": null, \"b\": true, \"i\": 42, \"d\": 1.5, \"s\": \"hi\", \"a\": [1, 2, 3], \"o\": {\"k\": \"v\"}}", "a document of one of each");
    check(v.is_object(), "the document is an object");
    check_int(v.size() as i64, 7, "seven members");
    check(v["n"].is_null(), "null is null");
    check(v["b"].is_bool() && v["b"].to_bool(false), "true is a bool");
    check(v["i"].is_int() && !v["i"].is_double(), "42 is an int");
    check(v["d"].is_double() && !v["d"].is_int(), "1.5 is a double");
    check(v["i"].is_number() && v["d"].is_number(), "both are numbers");
    check(v["s"].is_string(), "a string is a string");
    check(v["a"].is_array(), "an array is an array");
    check(v["o"].is_object(), "an object is an object");
    check_str(v["a"].type_name(), "array", "type_name");
    check_int(v["i"].to_int(0), 42, "an int reads as an int");
    check(v["i"].to_double(0.0) == 42.0, "an int reads as a double");
    check(v["d"].to_double(0.0) == 1.5, "a double reads as a double");
    check_int(v["d"].to_int(0), 1, "a double reads as an int, truncated");
    check_str(&v["s"].to_string_or(""), "hi", "a string reads as a string");
    check_str(v["s"].str(), "hi", "and without a copy");
    check_int(v["b"].to_int(0), 1, "true is 1");
    check(v["i"].to_bool(false), "42 is true");
    check(v["i"].present(), "a value that is there is true");
    check(!v["n"].present(), "a null is false");
    check(!v["missing"].present(), "and so is what is not there");
    check_int(v["a"].size() as i64, 3, "three elements");
    check_int(v["a"][1].to_int(0), 2, "an element by index");
    let sum: i64 = v["a"].elements().iter().map(|e| e.to_int(0)).sum();
    check_int(sum, 6, "iterating an array");
    let o = &v["o"];
    check_int(o.members().len() as i64, 1, "one member");
    check_str(&o.members()[0].0, "k", "the member's name");
    check_str(o.members()[0].1.str(), "v", "the member's value");
    check(o.has("k") && !o.has("nope"), "has()");
    check_int(v["s"].elements().len() as i64, 0, "iterating a string gives nothing");
    check_int(v["s"].size() as i64, 0, "and its size is 0, not its length");
});

rdil_test!(Json, forgiving, {
    let v = ok_parse("{\"a\": {\"b\": 7}, \"s\": \"text\"}", "a small document");
    check_int(v["a"]["b"].to_int(0), 7, "a member of a member");
    check_int(v["a"]["nope"].to_int(-1), -1, "a member that is not there");
    check_int(v["nope"]["deep"]["deeper"].to_int(-1), -1, "a chain through nothing");
    check_int(v["s"]["b"].to_int(-1), -1, "a member of a string");
    check_int(v["a"][3].to_int(-1), -1, "an index into an object");
    check_int(v["a"]["b"][0].to_int(-1), -1, "an index into a number");
    check_str(&v["a"].to_string_or("none"), "none", "an object read as a string");
    check(v["nope"].to_double(2.5) == 2.5, "a double default");
    check(v["nope"].to_bool(true), "a bool default");
    check(v["nope"].str().is_empty(), "str() of nothing is empty");
    check_int(v.size() as i64, 2, "and none of that added a member");
});

rdil_test!(Json, numbers, {
    let v = ok_parse("{\"id\": 9007199254740993, \"lat\": 0.1}", "a big id");
    check(v["id"].is_int(), "a big whole number is an int");
    check_int(v["id"].to_int(0), 9007199254740993, "and it is exact");
    check_str(&v.dump(), "{\"id\":9007199254740993,\"lat\":0.1}", "and it prints back exactly");
    check_str(&ok_parse("[0]", "zero").dump(), "[0]", "0");
    check_str(&ok_parse("[-0]", "minus zero").dump(), "[0]", "-0 is 0 as an int");
    check_str(&ok_parse("[-17]", "a negative").dump(), "[-17]", "a negative int");
    check_str(&ok_parse("[9223372036854775807]", "int64 max").dump(), "[9223372036854775807]", "the largest int64");
    check_str(&ok_parse("[-9223372036854775808]", "int64 min").dump(), "[-9223372036854775808]", "the smallest int64");
    check(ok_parse("[9223372036854775808]", "one past int64 max")[0].is_double(), "a whole number too big for an int64 is a double");
    check_str(&ok_parse("[3.0]", "a whole double").dump(), "[3.0]", "3.0 stays a double");
    check_str(&ok_parse("[1e3]", "an exponent").dump(), "[1000.0]", "1e3 is a double");
    check_str(&ok_parse("[1.5e-7]", "a small one").dump(), "[1.5e-07]", "1.5e-7");
    check_str(&ok_parse("[0.1]", "a tenth").dump(), "[0.1]", "0.1 is not 0.10000000000000001");
    let hard = "[0.30000000000000004,2.2250738585072014e-308,1.7976931348623157e+308]";
    check_str(&ok_parse(hard, "the awkward ones").dump(), hard, "the shortest round trip");
    check(!ok_parse("[1.0]", "a double").is_null(), "a document is not null");
    check_int(ok_parse("[1.9]", "truncation")[0].to_int(0), 1, "to_int truncates");
    check_int(ok_parse("[-1.9]", "truncation")[0].to_int(0), -1, "towards zero");
    for (t, w) in [("[01]", "a leading zero"), ("[+1]", "a leading plus"), ("[.5]", "a point with no digits before it"), ("[5.]", "a point with no digits after it"), ("[1e]", "an exponent with no digits"), ("[1e+]", "an exponent with a sign and no digits"), ("[NaN]", "NaN"), ("[Infinity]", "Infinity"), ("[-]", "a lone minus")] {
        bad_parse(t.as_bytes(), w);
    }
});

/// The process's LC_NUMERIC set to a locale with a decimal comma, and back when dropped.
struct DecimalComma(std::ffi::CString);

unsafe extern "C" {
    fn setlocale(category: std::ffi::c_int, locale: *const std::ffi::c_char) -> *const std::ffi::c_char;
}

/// As each C library numbers it.
const LC_NUMERIC: std::ffi::c_int = if cfg!(any(target_os = "linux", target_os = "android")) { 1 } else { 4 };

impl DecimalComma {
    /// None when this system has no such locale.
    fn set() -> Option<DecimalComma> {
        // SAFETY: a null locale asks for the name of the one set, copied before the next call.
        let was = unsafe {
            let p = setlocale(LC_NUMERIC, std::ptr::null());
            if p.is_null() {
                return None;
            }
            std::ffi::CStr::from_ptr(p).to_owned()
        };
        // SAFETY: NUL-terminated names; the suite's tests run one at a time.
        let set = [c"de-DE", c"de_DE.UTF-8", c"de_DE", c"pt-BR", c"pt_BR.UTF-8", c"German", c"fr_FR.UTF-8"].iter().any(|n| !unsafe { setlocale(LC_NUMERIC, n.as_ptr()) }.is_null());
        set.then_some(DecimalComma(was))
    }
}

impl Drop for DecimalComma {
    fn drop(&mut self) {
        // SAFETY: the name setlocale() gave.
        unsafe { setlocale(LC_NUMERIC, self.0.as_ptr()) };
    }
}

// JSON's decimal point is '.', whatever locale the process is in: strtod follows LC_NUMERIC,
// and under one with a decimal comma "1.5" read as 0.
rdil_test!(Json, numbers_under_a_decimal_comma, {
    let Some(comma) = DecimalComma::set() else { skip!("this system has no locale with a decimal comma to set") };
    unsafe extern "C" {
        fn strtod(s: *const std::ffi::c_char, end: *mut *mut std::ffi::c_char) -> f64;
    }
    // SAFETY: a NUL-terminated string; no end asked for.
    check(unsafe { strtod(c"1,5".as_ptr(), std::ptr::null_mut()) } == 1.5, "the C library reads a comma now");
    let v = ok_parse("[1.5, 0.1, -2.25e3, 3.0]", "doubles, under a decimal comma");
    let read = [&v[0], &v[1], &v[2]].map(|d| d.to_double(0.0));
    let text = v.dump();
    let hard = ok_parse("[0.30000000000000004]", "an awkward one").dump();
    drop(comma);
    check(read == [1.5, 0.1, -2250.0], "a double is read by JSON's point, not the locale's");
    check_str(&text, "[1.5,0.1,-2250.0,3.0]", "and printed with it");
    check_str(&hard, "[0.30000000000000004]", "the shortest round trip still holds");
});

rdil_test!(Json, strings, {
    let v = ok_parse("[\"a\\\"b\", \"c\\\\d\", \"e\\/f\", \"\\b\\f\\n\\r\\t\", \"\\u0041\", \"\\u00e9\", \"\\u20ac\", \"\\ud83d\\ude00\"]", "every escape");
    check_str(v[0].str(), "a\"b", "an escaped quote");
    check_str(v[1].str(), "c\\d", "an escaped backslash");
    check_str(v[2].str(), "e/f", "an escaped slash");
    check_str(v[3].str(), "\u{8}\u{c}\n\r\t", "the control escapes");
    check_str(v[4].str(), "A", "\\u0041");
    check_str(v[5].str(), "\u{e9}", "\\u00e9 is two bytes of UTF-8");
    check_str(v[6].str(), "\u{20ac}", "\\u20ac is three");
    check_str(v[7].str(), "\u{1f600}", "a surrogate pair is four");
    check_str(&Value::from("a\"b\\c\nd\te\u{1}").dump(), "\"a\\\"b\\\\c\\nd\\te\\u0001\"", "printing escapes what it must and no more");
    check_str(&Value::from("\u{20ac}").dump(), "\"\u{20ac}\"", "and leaves UTF-8 alone");
    check_str(&json::quote("a\nb"), "\"a\\nb\"", "quote() on its own");
    for (t, w) in [(&b"[\"\xff\xfe\"]"[..], "bytes that are not UTF-8"), (b"[\"\xc3\"]", "a lead byte with no continuation"), (b"[\"\xc0\xaf\"]", "an overlong spelling of '/'"), (b"[\"\xed\xa0\x80\"]", "a surrogate spelled in UTF-8"), (b"[\"\\ud83d\"]", "a high surrogate on its own"), (b"[\"\\ude00\"]", "a low surrogate on its own"), (b"[\"\\ud83dx\"]", "a high surrogate followed by text"), (b"[\"\\u00g0\"]", "a \\u escape that is not hex"), (b"[\"\\x41\"]", "an escape that is not one"), (b"[\"a\nb\"]", "a raw newline in a string"), (b"[\"unterminated]", "a string that never ends")] {
        bad_parse(t, w);
    }
    check_str(ok_parse("[\"\u{20ac}\"]", "UTF-8 in the text")[0].str(), "\u{20ac}", "UTF-8 is read as it stands");
});

rdil_test!(Json, strictness, {
    check_int(ok_parse("42", "a bare number").to_int(0), 42, "a number is a document");
    check_str(ok_parse("\"hi\"", "a bare string").str(), "hi", "a string is a document");
    check(ok_parse("true", "a bare bool").to_bool(false), "a bool is a document");
    check(ok_parse("null", "a bare null").is_null(), "a null is a document");
    check(ok_parse("  {}  ", "space around it").is_object(), "space around it is fine");
    check(ok_parse_with(b"\xef\xbb\xbf{}", "a byte order mark", Options::default()).is_object(), "a BOM is skipped");
    for (t, w) in [("", "nothing at all"), ("   ", "only space"), ("{} {}", "two documents"), ("{\"a\":1}x", "something after the document"), ("{", "an object that never ends"), ("[1,2", "an array that never ends"), ("{a:1}", "an unquoted name"), ("{\"a\" 1}", "a name with no colon"), ("{\"a\":1,}", "a trailing comma in an object"), ("[1,]", "a trailing comma in an array"), ("[1,,2]", "two commas"), ("[1 2]", "a missing comma"), ("tru", "a half-written literal"), ("[// a comment\n1]", "a comment, by default")] {
        bad_parse(t.as_bytes(), w);
    }
    let e = bad_parse(b"{\n  \"a\": 1,\n  \"b\": x\n}", "a bad value on line 3");
    check_int(e.line as i64, 3, "the line it stopped on");
    check_int(e.column as i64, 8, "the column");
    check(e.offset == 19, "the offset");
    check(!e.summary().is_empty(), "and a summary to show");
    check(e.summary().starts_with("3:8:"), "which leads with where");
    let deep = format!("{}{}", "[".repeat(400), "]".repeat(400));
    bad_parse(deep.as_bytes(), "400 deep, against a limit of 128");
    let roomy = Options { max_depth: 512, ..Options::default() };
    check(!ok_parse_with(deep.as_bytes(), "400 deep, against a limit of 512", roomy).is_null(), "and the limit is what says so");
    check(json::parse("{").is_err(), "a parse with nowhere to put the error still fails");
});

rdil_test!(Json, options, {
    let o = Options { comments: true, trailing_commas: true, ..Options::default() };
    let text = "{\n  // what this is\n  \"name\": \"config\",   /* and a note in the middle */\n  \"list\": [1, 2, 3,],\n}\n";
    let v = ok_parse_with(text.as_bytes(), "a file a person wrote", o);
    check_str(v["name"].str(), "config", "the member past the comments");
    check_int(v["list"].size() as i64, 3, "and the list past its trailing comma");
    check_str(&v.dump(), "{\"name\":\"config\",\"list\":[1,2,3]}", "printed back as plain JSON");
    check(ok_parse_with(b"[1] // trailing", "a comment after the document", o).is_array(), "a comment may follow the document");
    check(ok_parse_with(b"/* first */ [1]", "a comment before it", o).is_array(), "and precede it");
    bad_parse_with(b"[1] /* never closed", "an unterminated comment", o);
    bad_parse_with(b"[,]", "a comma with nothing before it", o);
    bad_parse_with(b"{,}", "the same in an object", o);
    bad_parse(b"[1,]", "a trailing comma with the default options");
});

rdil_test!(Json, building, {
    let mut body = json::object();
    *body.entry("from") = "DIL".into();
    *body.entry("version") = 13.into();
    *body.entry("ratio") = 0.5.into();
    *body.entry("on") = true.into();
    *body.entry("nothing") = ().into();
    check_str(&body.dump(), "{\"from\":\"DIL\",\"version\":13,\"ratio\":0.5,\"on\":true,\"nothing\":null}", "a body, built");
    let mut deep = Value::Null;
    *deep.entry("user").entry("name") = "Ada".into();
    *deep.entry("user").entry("tags").entry_at(1) = "second".into();
    check_str(&deep.dump(), "{\"user\":{\"name\":\"Ada\",\"tags\":[null,\"second\"]}}", "[] builds what is not there");
    *body.entry("version") = 14.into();
    body.set("from", "DIL again".into());
    check_int(body["version"].to_int(0), 14, "a member set again");
    check_int(body.size() as i64, 5, "and there is still one of it");
    check_str(body["from"].str(), "DIL again", "set() replaces too");
    check(body.remove("nothing"), "remove() says it removed one");
    check(!body.remove("nothing"), "and that there is no second one");
    check(!body.has("nothing"), "and it is gone");
    let mut list = json::array();
    list.push(1.into()).push("two".into()).push(3.5.into());
    let mut kv = json::object();
    kv.set("k", "v".into());
    list.push(kv);
    check_str(&list.dump(), "[1,\"two\",3.5,{\"k\":\"v\"}]", "an array, built");
    check_str(&json::object().dump(), "{}", "an empty object");
    check_str(&json::array().dump(), "[]", "an empty array");
    let mut scalar = Value::from(5);
    scalar.clear();
    check(scalar.is_null(), "clear() makes it null again");
    let copy = list.clone();
    check_str(&copy.dump(), &list.dump(), "a copy is the same document");
    let moved = list;
    check_str(moved[1].str(), "two", "and a move takes it");
});

rdil_test!(Json, every_integer_type, {
    let mut o = json::object();
    *o.entry("l") = (-7i64).into();
    *o.entry("ul") = 7u64.into();
    *o.entry("i6") = (-9_000_000_000i64).into();
    *o.entry("sz") = 3usize.into();
    o.set("count", vec![0; 3].len().into());
    check_str(&o.dump(), "{\"l\":-7,\"ul\":7,\"i6\":-9000000000,\"sz\":3,\"count\":3}", "long, unsigned long, int64_t, size_t");
    check(o["sz"].is_int(), "a size is an int");
    let big = Value::from(u64::MAX);
    check(big.is_double(), "UINT64_MAX is a double");
    check(big.to_double(0.0) > 1.8e19, "and positive");
    let edge = Value::from(i64::MAX as u64);
    check(edge.is_int() && edge.to_int(0) == i64::MAX, "INT64_MAX stays an int");
});

rdil_test!(Json, printing, {
    let v = ok_parse("{\"a\":[1,{\"b\":null}],\"c\":\"d\"}", "a nest");
    check_str(&v.dump(), "{\"a\":[1,{\"b\":null}],\"c\":\"d\"}", "compact has no spaces at all");
    let pretty = "{\n  \"a\": [\n    1,\n    {\n      \"b\": null\n    }\n  ],\n  \"c\": \"d\"\n}";
    check_str(&v.dump_indented(2), pretty, "and two spaces a level when asked");
    check_str(&ok_parse("{\"a\":{},\"b\":[]}", "empties").dump_indented(2), "{\n  \"a\": {},\n  \"b\": []\n}", "an empty container stays on its line");
    let mut out = "body=".to_string();
    v.dump_to(&mut out);
    check(out.starts_with("body=") && out.len() > 5, "dump_to() appends");
    check_str(&ok_parse("{\"z\":1,\"a\":2,\"m\":3}", "order").dump(), "{\"z\":1,\"a\":2,\"m\":3}", "members keep their order");
    let dup = ok_parse("{\"a\":1,\"a\":2}", "a duplicate name");
    check_int(dup["a"].to_int(0), 2, "the last of a duplicate name wins");
    check_int(dup.size() as i64, 1, "and there is one member, not two");
});

fn round_trip(text: &str, what: &str) {
    let a = match json::parse(text) {
        Ok(a) => a,
        Err(e) => return check(false, &format!("{what} -- {}", e.summary())),
    };
    let once = a.dump();
    match json::parse(&once) {
        Ok(b) => check_str(&b.dump(), &once, what),
        Err(e) => return check(false, &format!("{what} -- the printed form did not parse: {}", e.summary())),
    }
    match json::parse(&a.dump_indented(4)) {
        Ok(c) => check_str(&c.dump(), &once, "the pretty form is the same document"),
        Err(e) => check(false, &format!("{what} -- the pretty form did not parse: {}", e.summary())),
    }
}

rdil_test!(Json, round_trip, {
    round_trip("{}", "an empty object");
    round_trip("[]", "an empty array");
    round_trip("null", "a null");
    round_trip("[true,false,null]", "the literals");
    round_trip("[1,-2,3000000000,9007199254740993]", "ints");
    round_trip("[0.5,-0.25,1e+100,1.7976931348623157e+308]", "doubles");
    round_trip("[\"\",\"a\\\"b\",\"\\u0001\",\"\u{20ac}\",\"\u{1f600}\"]", "strings");
    round_trip("{\"a\":{\"b\":{\"c\":[1,[2,[3]]]}}}", "a nest");
    round_trip("{\"slideshow\":{\"author\":\"Yours Truly\",\"date\":\"date of publication\",\"slides\":[{\"title\":\"Wake up to WonderWidgets!\",\"type\":\"all\"},{\"items\":[\"Why <em>WonderWidgets</em> are great\",\"Who <em>buys</em> WonderWidgets\"],\"title\":\"Overview\",\"type\":\"all\"}],\"title\":\"Sample Slide Show\"}}", "what httpbin.org/json answers");
});

rdil_test!(Json, response, {
    let r = rdil_net::Response { status: 200, body: b"{\"slideshow\":{\"title\":\"Sample Slide Show\",\"slides\":[{\"title\":\"one\"},{\"title\":\"two\"}]}}".to_vec(), ..rdil_net::Response::new() };
    let v = r.json().unwrap_or_default();
    check_str(v["slideshow"]["title"].str(), "Sample Slide Show", "a response, parsed");
    check_int(v["slideshow"]["slides"].size() as i64, 2, "and its array");
    check_str(v["slideshow"]["slides"][1]["title"].str(), "two", "and into the array");
    let html = rdil_net::Response { body: b"<!doctype html>".to_vec(), ..rdil_net::Response::new() };
    match html.json() {
        Ok(_) => check(false, "a body that is not JSON parses to null"),
        Err(e) => check_int(e.line as i64, 1, "with a line"),
    }
    check(rdil_net::Response::new().json().unwrap_or_default().is_null(), "an empty body is null");
});

rdil_test!(Json, assigning_a_value_its_own_child, {
    let mut v = json::parse("{\"a\":1,\"data\":{\"x\":[1,2,3],\"y\":\"why\",\"z\":{\"q\":true}},\"b\":2}").unwrap_or_default();
    v = v["data"].clone();
    check_int(v.size() as i64, 3, "the child's members, by copy");
    check_int(v["x"].size() as i64, 3, "and its array");
    check_str(v["y"].str(), "why", "and its string");
    check(v["z"]["q"].to_bool(false), "and its object");
    let mut a = json::parse("[[\"one\",\"two\"],[3]]").unwrap_or_default();
    a = a[0].clone();
    check_int(a.size() as i64, 2, "an array's element, by copy");
    check_str(a[1].str(), "two", "with its contents");
    let mut m = json::parse("{\"k\":{\"p\":[10,20],\"s\":\"str\"},\"other\":[1]}").unwrap_or_default();
    m = std::mem::take(m.entry("k"));
    check_int(m.size() as i64, 2, "the child's members, by move");
    check_int(m["p"][1].to_int(0), 20, "and its array");
    check_str(m["s"].str(), "str", "and its string");
});

rdil_test_main!();
