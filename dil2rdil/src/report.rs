//! dil2rdil-report.md: what was translated, what was only in part, what was left out and
//! why, and what of CMakeLists.txt has no Cargo counterpart -- the list the person works
//! through by hand (R17).

#[derive(Default)]
pub struct Report {
    pub app: String,
    pub out: String,
    /// translated whole
    pub done: Vec<String>,
    /// (what, the statements that are `rdil::todo_cxx!`)
    pub partial: Vec<(String, Vec<String>)>,
    /// (what, why) not translated at all
    pub left_out: Vec<(String, String)>,
    /// native bodies: (component.function, failures)
    pub natives: Vec<(String, Vec<String>)>,
    pub notes: Vec<String>,
    pub cmake: Vec<String>,
    pub parse_errors: Vec<String>,
    pub copied: Vec<String>,
}

impl Report {
    pub fn todo_count(&self) -> usize {
        self.partial.iter().map(|(_, f)| f.len()).sum::<usize>() + self.natives.iter().map(|(_, f)| f.len()).sum::<usize>()
    }

    pub fn markdown(&self) -> String {
        let mut s = format!("# dil2rdil report: {}\n\nConverted to `{}`.\n\n", self.app, self.out);
        let natives_ok = self.natives.iter().filter(|(_, f)| f.is_empty()).count();
        s.push_str(&format!(
            "| | count |\n|---|---|\n| native bodies translated whole | {natives_ok} of {} |\n| C++ items translated whole | {} |\n| C++ items translated in part | {} |\n| C++ items left out | {} |\n| statements left as `rdil::todo_cxx!` | {} |\n\n",
            self.natives.len(),
            self.done.len(),
            self.partial.len(),
            self.left_out.len(),
            self.todo_count()
        ));
        s.push_str("`rdil::todo_cxx!` compiles in a debug build (and panics if reached) and refuses a release\nbuild: each one is a place to write the Rust by hand. The C++ it stands for is in a\ncomment above it.\n\n");
        if !self.natives.is_empty() {
            s.push_str("## Native bodies\n\n");
            for (what, f) in &self.natives {
                if f.is_empty() {
                    s.push_str(&format!("- `{what}`: translated\n"));
                } else {
                    s.push_str(&format!("- `{what}`: {} statement(s) to write\n", f.len()));
                    for x in f {
                        s.push_str(&format!("  - {x}\n"));
                    }
                }
            }
            s.push('\n');
        }
        if !self.partial.is_empty() {
            s.push_str("## C++ translated in part\n\n");
            for (what, f) in &self.partial {
                s.push_str(&format!("- `{what}`\n"));
                for x in f {
                    s.push_str(&format!("  - {x}\n"));
                }
            }
            s.push('\n');
        }
        if !self.left_out.is_empty() {
            s.push_str("## C++ left out (commented in the Rust)\n\n");
            for (what, why) in &self.left_out {
                s.push_str(&format!("- `{what}`: {why}\n"));
            }
            s.push('\n');
        }
        if !self.done.is_empty() {
            s.push_str("## C++ translated whole\n\n");
            for d in &self.done {
                s.push_str(&format!("- `{d}`\n"));
            }
            s.push('\n');
        }
        if !self.cmake.is_empty() {
            s.push_str("## CMakeLists.txt: not carried over\n\n");
            for c in &self.cmake {
                s.push_str(&format!("- {c}\n"));
            }
            s.push('\n');
        }
        if !self.notes.is_empty() {
            s.push_str("## Notes\n\n");
            for n in &self.notes {
                s.push_str(&format!("- {n}\n"));
            }
            s.push('\n');
        }
        if !self.parse_errors.is_empty() {
            s.push_str("## What libclang reported\n\n```\n");
            for e in self.parse_errors.iter().take(40) {
                s.push_str(e);
                s.push('\n');
            }
            s.push_str("```\n\n");
        }
        if !self.copied.is_empty() {
            s.push_str("## Copied as they are\n\n");
            for c in &self.copied {
                s.push_str(&format!("- {c}\n"));
            }
        }
        s
    }
}
