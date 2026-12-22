//! Source locations and diagnostics (dilc's dil_ast.h, first part).
//!
//! Messages are byte-identical to dilc's (DECISIONS.md D14): they are written here with
//! dilc's wording, and only messages that name C++ say the Rust thing instead, through
//! the one mapping table the differential tool reads.

use std::sync::Mutex;

/// A place in a source file: line and column from 1, and which file (0: the file being
/// compiled; else an id `register_loc_file` gave).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Loc {
    pub line: i32,
    pub col: i32,
    /// 0 is the file being compiled; anything else an id `loc_file_name` answers. The
    /// loader stamps an imported file's tokens with one, so an error found later (sema
    /// runs on the merged file under the compiled file's Diags) still names its file.
    pub file: i32,
}

impl Loc {
    pub fn new(line: i32, col: i32) -> Loc {
        Loc { line, col, file: 0 }
    }
}

/// One error or warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diag {
    pub loc: Loc,
    pub msg: String,
}

/// The files `Loc::file` names, process-wide: ids start at 1 and are never reused.
static LOC_FILES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The id of a file for `Loc::file`, the same one each time for one name.
pub fn register_loc_file(file: &str) -> i32 {
    let mut files = LOC_FILES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = files.iter().position(|f| f == file) {
        return i as i32 + 1;
    }
    files.push(file.to_string());
    files.len() as i32
}

/// The file an id names; None for 0 and unknown ids (the Diags' own file).
pub fn loc_file_name(id: i32) -> Option<String> {
    let files = LOC_FILES.lock().unwrap_or_else(|e| e.into_inner());
    (id >= 1 && id as usize <= files.len()).then(|| files[id as usize - 1].clone())
}

/// A file's errors and warnings.
#[derive(Debug, Default)]
pub struct Diags {
    file: String,
    items: Vec<Diag>,
    warnings: Vec<Diag>,
    muted: bool,
}

impl Diags {
    pub fn new(file: &str) -> Diags {
        Diags { file: file.to_string(), ..Diags::default() }
    }

    /// The same message at the same place once (a base checked once per component based
    /// on it said its error that many times).
    pub fn error(&mut self, loc: Loc, msg: impl Into<String>) {
        let msg = msg.into();
        if self.items.iter().any(|d| d.loc == loc && d.msg == msg) {
            return;
        }
        self.items.push(Diag { loc, msg });
    }

    /// Something the build goes on with, but a person should hear about. Muted while an
    /// imported component is checked, since its own file's run already said it.
    pub fn warn(&mut self, loc: Loc, msg: impl Into<String>) {
        if !self.muted {
            self.warnings.push(Diag { loc, msg: msg.into() });
        }
    }

    pub fn mute(&mut self, m: bool) {
        self.muted = m;
    }

    pub fn warnings(&self) -> &[Diag] {
        &self.warnings
    }

    pub fn failed(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn items(&self) -> &[Diag] {
        &self.items
    }
}
