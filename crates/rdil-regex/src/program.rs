//! What a pattern compiles to: instructions for the backtracking machine, the classes
//! they name, and how many groups and loop registers a match needs.

/// Flags, from the letters after the closing '/'.
pub mod flag {
    /// g: match, replace and split take every match
    pub const GLOBAL: u8 = 1;
    /// i: by Unicode's simple case folding (or JavaScript's Canonicalize without u)
    pub const IGNORE_CASE: u8 = 2;
    /// m: ^ and $ also match at line ends
    pub const MULTILINE: u8 = 4;
    /// s: '.' also matches a line end
    pub const DOT_ALL: u8 = 8;
    /// u: accepted; matching is always by code point
    pub const UNICODE: u8 = 16;
    /// y: a match must start where the search does
    pub const STICKY: u8 = 32;
}

/// One instruction of the backtracking machine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    /// a: the code point (canonical under IgnoreCase)
    Char,
    /// '.': anything but a line end, or anything under DotAll
    Any,
    /// a: the class index; neg: negated
    Class,
    /// try a, and on failure b
    Split,
    /// to a
    Jmp,
    /// a: capture slot (2 * group, 2 * group + 1)
    Save,
    Bol,
    Eol,
    /// \b, or \B when neg
    WordB,
    /// a: the group
    BackRef,
    /// a: loop register; remembers where a pass of the loop started
    Mark,
    /// a: loop register; fails when the pass matched nothing
    Progress,
    /// a: the pc after the matching LookEnd; neg: (?!...) or (?<!...)
    Look,
    LookEnd,
    Match,
    /// Inside a lookbehind: the same tests on the character before the position, which
    /// then moves left.
    CharB,
    AnyB,
    ClassB,
    BackRefB,
    /// A repetition's next pass begins: capture slots [a, b) are unset again, as
    /// ECMAScript's RepeatMatcher clears them.
    Reset,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Inst {
    pub op: Op,
    pub neg: bool,
    pub a: i32,
    pub b: i32,
}

impl Inst {
    pub fn new(op: Op) -> Self {
        Inst { op, neg: false, a: 0, b: 0 }
    }
}

/// A closed range of code points.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Range {
    pub lo: u32,
    pub hi: u32,
}

/// A parsed pattern.
#[derive(Clone, Default, Debug)]
pub struct Program {
    pub code: Vec<Inst>,
    /// Each class's ranges, sorted and apart (closed over case under i).
    pub classes: Vec<Vec<Range>>,
    /// Group 0 is the whole match.
    pub groups: usize,
    /// Loop registers.
    pub regs: usize,
    pub flags: u8,
    /// Per group, "" when unnamed; empty when the pattern names none.
    pub names: Vec<String>,
}
