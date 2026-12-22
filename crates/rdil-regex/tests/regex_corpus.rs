// rdil's regular expressions against what JavaScript (node) answers for the same pattern
// and subject: test, search, match, replace, replaceAll, split, four exec() calls
// (lastIndex's story), matchAll and named groups. The port of DIL's
// tests/text-strings/regex_test.cpp, interpreter half (rdilc's compiled matchers join in
// R3). Bad patterns are refused with a reason; a catastrophic one gives up.
//
//   cargo test -p rdil-regex --features props --test regex_corpus
//   node tools/regex/regex_expected.js         (regenerates the expected answers)

use rdil_regex::Regex;
use rdil_test::*;

#[path = "data/regex_expected.rs"]
mod expected;
use expected::{EXPECTED, Expected, PATTERNS};

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Every operation on a regexp of its own, as the oracle makes a new one for each.
fn check(re0: &Regex, e: &Expected, bad: &mut Vec<String>) {
    let (pat, fl) = PATTERNS[e.pattern];
    let mut fail = |what: &str, got: String, want: String| {
        bad.push(format!("{what}: /{pat}/{fl} on {:?}\n      got  {got}\n      want {want}", e.subject));
    };
    let fresh = || re0.fresh();
    if fresh().test(e.subject) != e.test {
        fail("test", format!("{}", !e.test), format!("{}", e.test));
    }
    let s = fresh().search(e.subject);
    if s != e.search {
        fail("search", s.to_string(), e.search.to_string());
    }
    let m = fresh().match_(e.subject);
    if m != strs(e.match_) {
        fail("match", format!("{m:?}"), format!("{:?}", e.match_));
    }
    let r = fresh().replace(e.subject, e.with, false);
    if r != e.replace {
        fail("replace", r, e.replace.into());
    }
    if let Some(want) = e.replace_all {
        let r = fresh().replace(e.subject, e.with, true);
        if r != want {
            fail("replaceAll", r, want.into());
        }
    }
    let sp = fresh().split(e.subject, -1);
    if sp != strs(e.split) {
        fail("split", format!("{sp:?}"), format!("{:?}", e.split));
    }
    // four exec() calls on one regexp: lastIndex's story
    let r = fresh();
    let mut exec = vec![];
    for _ in 0..4 {
        let m = r.exec(e.subject);
        exec.push(format!(
            "{}:{}:{}",
            m.index,
            r.last_index(),
            if m.found() { m.captures[0].as_str() } else { "" }
        ));
    }
    if exec != strs(e.exec) {
        fail("exec", format!("{exec:?}"), format!("{:?}", e.exec));
    }
    let all: Vec<String> = fresh()
        .match_all(e.subject)
        .iter()
        .map(|m| format!("{}:{}", m.index, m.captures.join("|")))
        .collect();
    if all != strs(e.all) {
        fail("matchAll", format!("{all:?}"), format!("{:?}", e.all));
    }
    let first = fresh().exec(e.subject);
    let mut groups = vec![];
    if first.found()
        && let Some(names) = &first.names
    {
        for n in names.iter().filter(|n| !n.is_empty()) {
            groups.push(format!("{n}={}", first.group(n)));
        }
    }
    if groups != strs(e.groups) {
        fail("groups", format!("{groups:?}"), format!("{:?}", e.groups));
    }
}

rdil_test!(regex, corpus_against_node, {
    let mut bad = vec![];
    let mut refused = 0;
    for e in EXPECTED {
        let (pat, fl) = PATTERNS[e.pattern];
        let r = Regex::new(pat, fl);
        if !r.is_valid() {
            refused += 1;
            bad.push(format!("/{pat}/{fl} refused: {}", r.error.clone().unwrap_or_default()));
            continue;
        }
        check(&r, e, &mut bad);
    }
    for b in bad.iter().take(12) {
        note!(b);
    }
    note!(format!("{} cases of {} patterns, {} differences, {refused} refused", EXPECTED.len(), PATTERNS.len(), bad.len()));
    compare!(bad.len(), 0);
});

rdil_test!(regex, refuses_with_a_reason, {
    let cases = [
        ("(", ""),
        ("a)", ""),
        ("[a-", ""),
        ("[z-a]", ""),
        ("*a", ""),
        ("a{3,1}", ""),
        ("\\1(a)(b)\\3", ""),
        ("a", "gg"),
        ("a", "q"),
        ("\\", ""),
        ("(?<a>x)(?<a>y)", ""),
        ("(?<a>x)\\k<b>", ""),
        ("\\k<a>", ""),
        ("(?<1a>x)", ""),
        ("(?<=a)*b", ""),
        ("\\p{Nope}", ""),
        ("\\p{sc=Nope}", ""),
        ("\\p{Foo=Latin}", ""),
        ("\\p{L", ""),
        ("[a-\\p{L}]", ""),
    ];
    for (p, f) in cases {
        let r = Regex::new(p, f);
        expect2!(!r.is_valid() && r.error.as_ref().is_some_and(|e| !e.is_empty()), format!("/{p}/{f} was accepted"));
    }
});

rdil_test!(regex, catastrophic_pattern_gives_up, {
    let r = Regex::new("(a*)*b", "");
    verify!(r.is_valid());
    let s = "a".repeat(40);
    let t0 = std::time::Instant::now();
    verify!(!r.test(&s));
    note!(format!("gave up after {} ms", t0.elapsed().as_millis()));
});

rdil_test_main!();
