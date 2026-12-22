//! DIL's tests/net-http/json_stream_dtest.cpp: rdil-json streamed -- Parser, Reader,
//! ElementStream. The central claim: for every document in the corpus, split at every
//! byte (and fed a byte at a time), the push parser builds what parse() builds, or fails
//! with the same message at the same line, column and offset.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-net-core/json_stream

use rdil_json::stream::{token_name, ElementStream, Handler, Ignore, Parser, Reader, TokenKind};
use rdil_json::{self as json, Options, Value};
use rdil_test::{compare, expect, expect2, rdil_test, rdil_test_main, verify};

/// Events in, a Value out -- independently of the library's own builder.
#[derive(Default)]
struct Collect {
    stack: Vec<Value>,
    keys: Vec<String>,
    done: Vec<Value>,
}

impl Collect {
    fn add(&mut self, v: Value) {
        match self.stack.last_mut() {
            None => self.done.push(v),
            Some(top) if top.is_array() => {
                top.push(v);
            }
            Some(top) => {
                let k = self.keys.last().cloned().unwrap_or_default();
                top.set(&k, v);
            }
        }
    }
    fn end(&mut self) -> bool {
        let v = self.stack.pop().unwrap_or_default();
        self.keys.pop();
        self.add(v);
        true
    }
}

impl Handler for Collect {
    fn begin_object(&mut self) -> bool {
        self.stack.push(json::object());
        self.keys.push(String::new());
        true
    }
    fn begin_array(&mut self) -> bool {
        self.stack.push(json::array());
        self.keys.push(String::new());
        true
    }
    fn end_object(&mut self) -> bool {
        self.end()
    }
    fn end_array(&mut self) -> bool {
        self.end()
    }
    fn key(&mut self, k: &str) -> bool {
        if let Some(last) = self.keys.last_mut() {
            *last = k.to_string();
        }
        true
    }
    fn string(&mut self, s: &str) -> bool {
        self.add(Value::from(s));
        true
    }
    fn integer(&mut self, i: i64) -> bool {
        self.add(Value::Int(i));
        true
    }
    fn number(&mut self, d: f64) -> bool {
        self.add(Value::Double(d));
        true
    }
    fn boolean(&mut self, b: bool) -> bool {
        self.add(Value::Bool(b));
        true
    }
    fn null(&mut self) -> bool {
        self.add(Value::Null);
        true
    }
}

struct Case {
    text: Vec<u8>,
    relaxed: bool,
}

fn corpus() -> Vec<Case> {
    let mut c = Vec::new();
    let good = |c: &mut Vec<Case>, t: &[u8]| c.push(Case { text: t.to_vec(), relaxed: false });
    let relaxed = |c: &mut Vec<Case>, t: &[u8]| c.push(Case { text: t.to_vec(), relaxed: true });
    for t in [
        &b"{\"n\": null, \"b\": true, \"f\": false, \"i\": 42, \"d\": 1.5, \"s\": \"hi\", \"a\": [1, 2, 3], \"o\": {\"k\": \"v\"}}"[..],
        b"[]",
        b"{}",
        b"  [ [ [ ] ] , { } ]  ",
        b"0",
        b"-0",
        b"12345678901234567890",
        b"-9223372036854775808",
        b"9223372036854775807",
        b"[1e10, 1E-3, 2.5e+2, -0.0, 0.25]",
        b"\"\\\"\\\\\\/\\b\\f\\n\\r\\t\"",
        b"\"\\u00e9\\u4e2d\\ud83d\\ude00\"",
        b"\"caf\xc3\xa9 \xe4\xb8\xad \xf0\x9f\x98\x80\"",
        b"\xef\xbb\xbf{\"bom\": 1}",
        b"{\"a\": 1, \"a\": 2, \"b\": [true, null]}",
        b"true",
        b"null",
        b"[\"a\", \"b\"]\n",
    ] {
        good(&mut c, t);
    }
    for t in [&b"[1, 2, 3,]"[..], b"{\"a\": 1, /* c */ \"b\": 2, // x\n}", b"// lead\n[1 /**/, 2]", b"[1]//trailing", b"[1]/**/"] {
        relaxed(&mut c, t);
    }
    for t in [
        &b"[01]"[..], b"[+1]", b"[.5]", b"[5.]", b"[1e]", b"[1e+]", b"[NaN]", b"[Infinity]", b"[-]", b"[\"\xff\xfe\"]", b"[\"\xc3\"]", b"[\"\xc0\xaf\"]", b"[\"\xed\xa0\x80\"]", b"[\"\\ud83d\"]", b"[\"\\ude00\"]", b"[\"\\ud83dx\"]", b"[\"\\u00g0\"]", b"[\"\\x41\"]", b"[\"a\nb\"]", b"[\"unterminated]", b"", b"   ", b"{} {}", b"{\"a\":1}x", b"{", b"[1,2", b"{a:1}", b"{\"a\" 1}", b"{\"a\":1,}", b"[1,]", b"[1,,2]", b"[1 2]", b"tru", b"[// a comment\n1]", b"{\n  \"a\": 1,\n  \"b\": x\n}", b"[1,]", b"-", b"1.", b"1e", b"1e-", b"\"\\u12", b"\"\\ud83d\\", b"\"\\ud83d\\u", b"\"\\ud83d\\ud8", b"\"\\ud83d\\u0041\"", b"\"\\", b"\"abc", b"\"\xe4\xb8", b"\"\xe4\x41\"", b"\xef", b"\xef\xbb", b"\xef\xbb\xbf", b"\xef\x41", b"[1]]", b"{\"a\"", b"{\"a\":", b"{\"a\":1", b"[", b"[1", b"[1,", b"nul", b"nulL", b"tRue", b"[1.5.2]", b"[-a]", b"[\x01]", b"{\"a\":1 \"b\"}",
    ] {
        good(&mut c, t);
    }
    for t in [&b"[1] /* never closed"[..], b"[,]", b"{,}", b"[1] /", b"/", b"[/1]", b"[1 / 2]", b"/* x */", b"[1]/*", b"[1]/**", b"{\"a\":1,,}"] {
        relaxed(&mut c, t);
    }
    c
}

fn options_for(k: &Case) -> Options {
    if k.relaxed { Options { comments: true, trailing_commas: true, ..Options::default() } } else { Options::default() }
}

fn whole(k: &Case) -> String {
    match json::parse_with(&k.text, options_for(k)) {
        Ok(v) => format!("ok {}", v.dump()),
        Err(e) => format!("error {} @{}", e.summary(), e.offset),
    }
}

fn streamed(k: &Case, cuts: &[usize]) -> String {
    let mut h = Collect::default();
    let (ok, err) = {
        let mut p = Parser::new(&mut h, options_for(k), false);
        let mut at = 0;
        let mut ok = true;
        for &cut in cuts {
            if ok {
                ok = p.feed(&k.text[at..cut]);
            }
            at = cut;
        }
        if ok {
            ok = p.feed(&k.text[at..]);
        }
        if ok {
            ok = p.finish();
        }
        (ok, p.error().clone())
    };
    if !ok {
        return format!("error {} @{}", err.summary(), err.offset);
    }
    if h.done.len() != 1 {
        return format!("wrong number of values: {}", h.done.len());
    }
    format!("ok {}", h.done[0].dump())
}

fn printable(s: &[u8]) -> String {
    s.iter().map(|&c| if (0x20..0x7f).contains(&c) { (c as char).to_string() } else { format!("\\x{c:02x}") }).collect()
}

rdil_test!(JsonStream, every_split_agrees_with_parse, {
    let mut checked = 0;
    for k in corpus() {
        let want = whole(&k);
        let mut splits: Vec<Vec<usize>> = vec![vec![]];
        for i in 1..k.text.len() {
            splits.push(vec![i]);
        }
        splits.push((1..k.text.len()).collect());
        for cuts in &splits {
            let got = streamed(&k, cuts);
            checked += 1;
            if got != want {
                let where_ = if cuts.is_empty() { "whole".to_string() } else if cuts.len() == 1 { format!("split at {}", cuts[0]) } else { "a byte at a time".to_string() };
                expect2!(false, format!("'{}' ({where_}): got [{got}], parse() says [{want}]", printable(&k.text)));
                break;
            }
        }
    }
    expect!(checked > 500);
});

rdil_test!(JsonStream, depth_limit_matches, {
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    let k = Case { text: deep.into_bytes(), relaxed: false };
    compare!(streamed(&k, &[]), whole(&k));
    compare!(streamed(&k, &[50, 100, 150]), whole(&k));
});

rdil_test!(JsonStream, handler_can_stop, {
    struct StopAtSecond {
        ints: i32,
    }
    impl Handler for StopAtSecond {
        fn integer(&mut self, _: i64) -> bool {
            self.ints += 1;
            self.ints < 2
        }
    }
    let mut h = StopAtSecond { ints: 0 };
    let (fed, msg, fin) = {
        let mut p = Parser::new(&mut h, Options::default(), false);
        let fed = p.feed(b"[1, 2, 3]");
        let msg = p.error().message;
        (fed, msg, p.finish())
    };
    verify!(!fed);
    compare!(h.ints, 2);
    compare!(msg, "stopped");
    verify!(!fin);
});

rdil_test!(JsonStream, number_at_end_waits_for_finish, {
    let mut h = Collect::default();
    let mut p = Parser::new(&mut h, Options::default(), false);
    verify!(p.feed(b"12"));
    verify!(p.feed(b"34"));
    verify!(p.finish());
    drop(p);
    compare!(h.done.len(), 1);
    compare!(h.done[0].to_int(0), 1234);
});

rdil_test!(JsonStream, number_does_not_arrive_early, {
    let mut h = Collect::default();
    {
        let mut p = Parser::new(&mut h, Options::default(), false);
        verify!(p.feed(b"12"));
        verify!(p.feed(b"34"));
    }
    compare!(h.done.len(), 0);
});

rdil_test!(JsonStream, multiple_values, {
    let mut h = Collect::default();
    let values = {
        let mut p = Parser::new(&mut h, Options::default(), true);
        verify!(p.feed(b"{\"a\":1}\n{\"a\":2}\n[3] 4 \"five\"\n"));
        verify!(p.finish());
        p.values()
    };
    compare!(h.done.len(), 5);
    compare!(values, 5);
    compare!(h.done[3].to_int(0), 4);
    let mut empty = Collect::default();
    let mut q = Parser::new(&mut empty, Options::default(), true);
    verify!(q.finish());
});

rdil_test!(JsonStream, depth_and_offset, {
    let mut h = Ignore;
    let mut p = Parser::new(&mut h, Options::default(), false);
    verify!(p.feed(b"[{\"a\": ["));
    compare!(p.depth(), 3);
    compare!(p.offset(), 8);
});

rdil_test!(JsonStream, reader_tokens, {
    let mut r = Reader::of("{\"a\": [1, 2.5, \"x\", true, null], \"b\": {}}");
    let mut got = String::new();
    loop {
        let t = r.next();
        got.push_str(token_name(t.kind));
        if matches!(t.kind, TokenKind::Key | TokenKind::String) {
            got.push(':');
            got.push_str(&t.text);
        }
        got.push(' ');
        if matches!(t.kind, TokenKind::End | TokenKind::Bad) {
            break;
        }
    }
    compare!(got, "begin-object key:a begin-array int double string:x bool null end-array key:b begin-object end-object end-object end ");
    compare!(r.next().kind, TokenKind::End);
});

rdil_test!(JsonStream, reader_needs_more, {
    let mut r = Reader::new(Options::default(), false);
    r.append(b"[1, 2");
    compare!(r.next().kind, TokenKind::BeginArray);
    compare!(r.next().kind, TokenKind::Int);
    compare!(r.next().kind, TokenKind::NeedMore);
    r.append(b"3]");
    let t = r.next().clone();
    compare!(t.kind, TokenKind::Int);
    compare!(t.i, 23);
    compare!(r.next().kind, TokenKind::EndArray);
    compare!(r.next().kind, TokenKind::NeedMore);
    r.close();
    compare!(r.next().kind, TokenKind::End);
});

rdil_test!(JsonStream, reader_skip, {
    let mut r = Reader::of("{\"skip\": {\"x\": [1, {\"y\": 2}]}, \"keep\": 7}");
    compare!(r.next().kind, TokenKind::BeginObject);
    compare!(r.next().text.clone(), "skip");
    verify!(r.skip());
    let k = r.next().clone();
    compare!(k.kind, TokenKind::Key);
    compare!(k.text, "keep");
    compare!(r.next().i, 7);
    compare!(r.depth(), 1);
    let mut s = Reader::of("[[1, [2, 3]], 4]");
    s.next();
    compare!(s.next().kind, TokenKind::BeginArray);
    verify!(s.skip());
    compare!(s.next().i, 4);
});

rdil_test!(JsonStream, reader_skip_across_appends, {
    let mut r = Reader::new(Options::default(), false);
    r.append(b"{\"a\": [1, [2,");
    r.next();
    r.next();
    verify!(r.skip());
    compare!(r.next().kind, TokenKind::NeedMore);
    r.append(b" 3]], \"b\": 1}");
    r.close();
    let t = r.next().clone();
    compare!(t.kind, TokenKind::Key);
    compare!(t.text, "b");
});

rdil_test!(JsonStream, reader_read_value, {
    let mut r = Reader::new(Options::default(), false);
    r.append(b"[{\"a\": [1, 2]}, \"s\", {\"b\"");
    compare!(r.next().kind, TokenKind::BeginArray);
    let mut v = Value::Null;
    compare!(r.read_value(&mut v), TokenKind::BeginObject);
    compare!(v.dump(), "{\"a\":[1,2]}");
    compare!(r.read_value(&mut v), TokenKind::String);
    compare!(v.str(), "s");
    compare!(r.read_value(&mut v), TokenKind::NeedMore);
    r.append(b": true}]");
    r.close();
    compare!(r.read_value(&mut v), TokenKind::BeginObject);
    compare!(v.dump(), "{\"b\":true}");
    compare!(r.read_value(&mut v), TokenKind::EndArray);
    compare!(r.read_value(&mut v), TokenKind::End);
});

rdil_test!(JsonStream, reader_bad, {
    let mut r = Reader::of("[1, x]");
    r.next();
    r.next();
    compare!(r.next().kind, TokenKind::Bad);
    compare!(r.next().kind, TokenKind::Bad);
    compare!(r.error().offset, 4);
    verify!(!r.skip());
});

rdil_test!(JsonStream, elements_at_pointer, {
    let mut got: Vec<String> = Vec::new();
    let (found, n) = {
        let mut s = ElementStream::new("/data/items", |v: Value| {
            got.push(v.dump());
            true
        }, Options::default());
        let text = "{\"meta\": {\"items\": [0]}, \"data\": {\"n\": 3, \"items\": [{\"id\": 1}, [2, 2], \"three\", 4, null]}, \"after\": [9]}";
        for c in text.bytes() {
            verify!(s.feed(&[c]));
        }
        verify!(s.finish());
        (s.found(), s.elements())
    };
    verify!(found);
    compare!(n, 5);
    compare!(got.len(), 5);
    compare!(got[0], "{\"id\":1}");
    compare!(got[1], "[2,2]");
    compare!(got[2], "\"three\"");
    compare!(got[4], "null");
});

rdil_test!(JsonStream, elements_root_and_index, {
    let mut got: Vec<i64> = Vec::new();
    {
        let mut root = ElementStream::new("", |v: Value| {
            got.push(v.to_int(0));
            true
        }, Options::default());
        verify!(root.feed(b"[1, 2, 3]"));
        verify!(root.finish());
    }
    compare!(got.len(), 3);
    got.clear();
    {
        let mut nth = ElementStream::new("/1/rows", |v: Value| {
            got.push(v.to_int(0));
            true
        }, Options::default());
        verify!(nth.feed(b"[{\"rows\": [7]}, {\"rows\": [8, 9]}]"));
        verify!(nth.finish());
    }
    compare!(got.len(), 2);
    compare!(got[0], 8);
    got.clear();
    {
        let mut esc = ElementStream::new("/a~1b/m~0n", |v: Value| {
            got.push(v.to_int(0));
            true
        }, Options::default());
        verify!(esc.feed(b"{\"a/b\": {\"m~n\": [5]}}"));
        verify!(esc.finish());
    }
    compare!(got.len(), 1);
});

rdil_test!(JsonStream, elements_not_found, {
    let mut n = 0;
    let found = {
        let mut s = ElementStream::new("/items", |_| {
            n += 1;
            true
        }, Options::default());
        verify!(s.feed(b"{\"items\": {\"not\": \"an array\"}}"));
        verify!(s.finish());
        s.found()
    };
    verify!(!found);
    compare!(n, 0);
});

rdil_test!(JsonStream, elements_stop_and_bad, {
    let mut n = 0;
    let (fed, msg) = {
        let mut s = ElementStream::new("", |_| {
            n += 1;
            n < 2
        }, Options::default());
        let fed = s.feed(b"[1, 2, 3]");
        (fed, s.error().message)
    };
    verify!(!fed);
    compare!(n, 2);
    compare!(msg, "stopped");
    let mut bad = ElementStream::new("", |_| true, Options::default());
    verify!(!bad.feed(b"[1, 2 3]"));
    compare!(bad.error().message, "expected ',' or ']'");
});

rdil_test!(JsonStream, ndjson, {
    let mut got: Vec<String> = Vec::new();
    {
        let mut s = ElementStream::ndjson(|v: Value| {
            got.push(v.dump());
            true
        }, Options::default());
        let text = b"{\"a\":1}\n{\"a\":2}\r\n\n[3]\n7\n";
        for chunk in text.chunks(3) {
            verify!(s.feed(chunk));
        }
        verify!(s.finish());
    }
    compare!(got.len(), 4);
    compare!(got[3], "7");
});

rdil_test!(JsonStream, big_list_one_element_at_a_time, {
    let mut text = String::from("{\"rows\": [");
    for i in 0..50000 {
        if i > 0 {
            text.push(',');
        }
        text.push_str(&format!("{{\"id\": {i}, \"name\": \"row {i}\"}}"));
    }
    text.push_str("]}");
    let (mut sum, mut n) = (0i64, 0usize);
    {
        let mut s = ElementStream::new("/rows", |v: Value| {
            sum += v["id"].to_int(0);
            n += 1;
            v["name"].str() == format!("row {}", v["id"].to_int(0))
        }, Options::default());
        for chunk in text.as_bytes().chunks(1000) {
            verify!(s.feed(chunk));
        }
        verify!(s.finish());
    }
    compare!(n, 50000);
    compare!(sum, 50000i64 * 49999 / 2);
});

rdil_test_main!();
