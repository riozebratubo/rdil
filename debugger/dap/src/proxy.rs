//! The proxy: a DAP client on one side (stdin/stdout), lldb-dap on the other, and the
//! .dilmap between them.
//!
//! What it changes on the way:
//!
//! * `launch` / `attach`: the maps are loaded (the `dilmaps` folders, or the program's build
//!   folder), and lldb-dap's initCommands gain Rust's formatters, rdil's
//!   (debugger/lldb/rdil_lldb.py) and a step-in that keeps out of std and the runtime.
//! * `setBreakpoints` on a .dil: one on the first .rs line of each statement, in every
//!   generated file that .dil became; the answer is said back in .dil lines.
//! * `stackTrace`: a frame on a mapped line is shown at its .dil line, named in DIL's terms
//!   (`Kinds::h3` is `MouseArea.onClicked`); a frame in the scaffolding around it is subtle.
//! * `variables` of such a frame: a local and a parameter by their DIL names (`l0_s` is `s`).
//! * `evaluate` in such a frame: the DIL names of its locals and its component's properties
//!   are put back into Rust's (`s` is `l0_s`, `taps` is `self->taps`).
//! * `next` / `stepIn` from a .dil line: stepped again while the program is still on that
//!   line, or in the scaffolding of the generated file -- a step is one DIL statement.
//! * `breakpoint` events: in .dil lines.
//!
//! Everything else goes through untouched, both ways.

use crate::dilmap::{key, DilMaps};
use rdil_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;

/// Reads one framed DAP message; None at the end of the stream.
pub fn read_message(r: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let l = line.trim_end();
        if l.is_empty() {
            if length.is_some() {
                break;
            }
            continue;
        }
        if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse::<usize>().ok();
        }
    }
    let mut body = vec![0u8; length?];
    r.read_exact(&mut body).ok()?;
    rdil_json::parse(&String::from_utf8_lossy(&body)).ok()
}

pub fn write_message(w: &mut impl Write, v: &Value) -> bool {
    let body = v.dump();
    w.write_all(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes()).is_ok() && w.write_all(body.as_bytes()).is_ok() && w.flush().is_ok()
}

enum Msg {
    Client(Value),
    Adapter(Value),
    ClientGone,
    AdapterGone,
}

/// What an answer to a request the proxy made itself is for.
enum Internal {
    /// one of a .dil's setBreakpoints, sent to one .rs file: the client's request, which
    /// .rs file, and the .dil lines asked (by position)
    Breakpoints { client_seq: i64, part: usize },
    /// the stack after a step stopped: is it still the same DIL statement?
    StepCheck { thread: i64 },
    /// a step the proxy repeated: its answer is its own
    Drop,
}

/// One .dil setBreakpoints in flight: its parts, one per .rs file.
struct BpRequest {
    client_req: Value,
    dil_path: String,
    /// per asked breakpoint: (the .dil line it went to, per part the index in that part's list)
    asked: Vec<(u32, Vec<Option<usize>>)>,
    answers: Vec<Option<Value>>,
}

/// A step the client asked for, being finished.
struct Stepping {
    command: String,
    args: Value,
    /// where it started: the .rs file key, the .dil line, the frame's name
    from: (String, u32, String),
    tries: u32,
}

pub struct Options {
    pub lldb_dap: PathBuf,
    pub init_commands: Vec<String>,
    /// DAP messages both ways, one JSON a line (RDIL_DAP_TRACE)
    pub trace: Option<PathBuf>,
}

pub struct Proxy {
    opt: Options,
    adapter_in: ChildStdin,
    child: Child,
    maps: DilMaps,
    next_seq: i64,
    internal: BTreeMap<i64, Internal>,
    bp_requests: BTreeMap<i64, BpRequest>,
    /// lldb's breakpoint id -> the .dil place it stands for
    bp_places: BTreeMap<i64, (String, u32)>,
    /// the client's requests awaiting an answer: seq -> (command, arguments)
    pending: BTreeMap<i64, (String, Value)>,
    /// frame id -> (map index by rs key, body index)
    frames: BTreeMap<i64, (String, Option<usize>)>,
    /// variablesReference of a mapped frame's scopes -> frame id
    scopes: BTreeMap<i64, i64>,
    stepping: BTreeMap<i64, Stepping>,
    trace: Option<std::fs::File>,
    /// the top frame of the last stackTrace the client saw, when on a .dil line: (.rs key,
    /// .dil line, frame name) -- where a step starts
    top: Option<(String, u32, String)>,
}

const INTERNAL_BASE: i64 = 1_000_000_000;

impl Proxy {
    fn trace(&mut self, dir: &str, v: &Value) {
        if let Some(f) = &mut self.trace {
            let _ = writeln!(f, "{{\"dir\": \"{dir}\", \"msg\": {}}}", v.dump());
        }
    }

    fn send_client(&mut self, v: &Value) {
        self.trace("<-", v);
        write_message(&mut std::io::stdout().lock(), v);
    }

    fn send_adapter(&mut self, v: &Value) {
        self.trace("->", v);
        write_message(&mut self.adapter_in, v);
    }

    fn request_internal(&mut self, command: &str, args: Value, what: Internal) {
        self.next_seq += 1;
        let seq = self.next_seq;
        let mut m = rdil_json::object();
        m.set("seq", seq.into());
        m.set("type", "request".into());
        m.set("command", command.into());
        m.set("arguments", args);
        self.internal.insert(seq, what);
        self.send_adapter(&m);
    }

    fn respond_client(&mut self, req: &Value, body: Value, success: bool, message: &str) {
        let mut r = rdil_json::object();
        r.set("seq", 0.into());
        r.set("type", "response".into());
        r.set("request_seq", req.get("seq").clone());
        r.set("success", success.into());
        r.set("command", req.get("command").clone());
        if !message.is_empty() {
            r.set("message", message.into());
        }
        r.set("body", body);
        self.send_client(&r);
    }

    // -- client -> adapter -----------------------------------------------------------------

    fn on_client(&mut self, mut m: Value) {
        let command = m.get("command").to_str("").to_string();
        let seq = m.get("seq").to_int(0);
        if m.get("type").to_str("") != "request" {
            self.send_adapter(&m);
            return;
        }
        match command.as_str() {
            "launch" | "attach" => {
                let args = m.entry("arguments");
                let mut dirs: Vec<PathBuf> = args.get("dilmaps").elements().iter().map(|d| PathBuf::from(d.to_str(""))).collect();
                if dirs.is_empty() {
                    dirs = DilMaps::dirs_for_program(args.get("program").to_str(""));
                }
                if let Ok(extra) = std::env::var("RDIL_DILMAPS") {
                    dirs.extend(std::env::split_paths(&extra));
                }
                self.maps = DilMaps::load(&dirs);
                let init = args.entry("initCommands");
                if !init.is_array() {
                    *init = rdil_json::array();
                }
                for c in &self.opt.init_commands {
                    init.push(c.as_str().into());
                }
                // rdil_lldb.py names components from the same maps
                if self.opt.init_commands.iter().any(|c| c.contains("rdil_lldb.py")) && !dirs.is_empty() {
                    let list = dirs.iter().map(|d| d.to_string_lossy().replace('\\', "/")).collect::<Vec<_>>().join(";");
                    init.push(format!("rdil-maps {list}").as_str().into());
                }
                args.remove("dilmaps");
                let note = format!("rdil-dap: {} .dilmap file(s) from {}", self.maps.maps.len(), dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", "));
                self.output(&note);
            }
            "setBreakpoints" => {
                let path = m.get("arguments").get("source").get("path").to_str("").to_string();
                if path.to_ascii_lowercase().ends_with(".dil") {
                    self.set_dil_breakpoints(m);
                    return;
                }
            }
            "next" | "stepIn" => {
                let thread = m.get("arguments").get("threadId").to_int(0);
                if let Some(from) = self.top_place(thread) {
                    self.stepping.insert(thread, Stepping { command: command.clone(), args: m.get("arguments").clone(), from, tries: 0 });
                }
            }
            "continue" | "stepOut" | "pause" => {
                let thread = m.get("arguments").get("threadId").to_int(0);
                self.stepping.remove(&thread);
            }
            "evaluate" | "setExpression" => {
                let frame = m.get("arguments").get("frameId").to_int(-1);
                let field = "expression";
                let expr = m.get("arguments").get(field).to_str("").to_string();
                if let Some(e) = self.rust_expression(frame, &expr) {
                    m.entry("arguments").set(field, e.into());
                }
            }
            "setVariable" => {
                let r = m.get("arguments").get("variablesReference").to_int(0);
                let name = m.get("arguments").get("name").to_str("").to_string();
                if let Some(rust) = self.scopes.get(&r).and_then(|f| self.local_rust_name(*f, &name)) {
                    m.entry("arguments").set("name", rust.into());
                }
            }
            _ => {}
        }
        self.pending.insert(seq, (command, m.get("arguments").clone()));
        self.send_adapter(&m);
    }

    fn output(&mut self, text: &str) {
        let mut ev = rdil_json::object();
        ev.set("seq", 0.into());
        ev.set("type", "event".into());
        ev.set("event", "output".into());
        let mut b = rdil_json::object();
        b.set("category", "console".into());
        b.set("output", format!("{text}\n").into());
        ev.set("body", b);
        self.send_client(&ev);
    }

    /// A .dil's breakpoints: on the generated lines, one request per .rs file it became.
    fn set_dil_breakpoints(&mut self, m: Value) {
        let args = m.get("arguments");
        let dil_path = args.get("source").get("path").to_str("").to_string();
        let maps: Vec<(String, Vec<(u32, u32)>)> = self
            .maps
            .for_dil(&dil_path)
            .iter()
            .map(|map| (map.rs.clone(), args.get("breakpoints").elements().iter().map(|b| map.rs_for(b.get("line").to_int(0) as u32).unwrap_or((0, 0))).collect()))
            .collect();
        let asked: Vec<&Value> = args.get("breakpoints").elements().iter().collect();
        if maps.is_empty() {
            // nothing compiled from it (yet): every breakpoint stays unverified
            let mut bps = rdil_json::array();
            for b in &asked {
                let mut o = rdil_json::object();
                o.set("verified", false.into());
                o.set("line", b.get("line").clone());
                o.set("message", "no .dilmap names this file: build it with debug info (cargo build --profile rdbg)".into());
                bps.push(o);
            }
            let mut body = rdil_json::object();
            body.set("breakpoints", bps);
            self.respond_client(&m, body, true, "");
            return;
        }
        let client_seq = m.get("seq").to_int(0);
        let mut req = BpRequest { client_req: m.clone(), dil_path: dil_path.clone(), asked: Vec::new(), answers: vec![None; maps.len()] };
        for (k, b) in asked.iter().enumerate() {
            let line = b.get("line").to_int(0) as u32;
            let mut per_part = Vec::new();
            let mut went = line;
            for (_, lines) in &maps {
                let (d, _) = lines[k];
                if d > 0 {
                    went = d;
                }
                per_part.push(None);
            }
            req.asked.push((went, per_part));
        }
        for (part, (rs, lines)) in maps.iter().enumerate() {
            let mut bps = rdil_json::array();
            let mut n = 0;
            for (k, b) in asked.iter().enumerate() {
                let (d, r) = lines[k];
                if d == 0 {
                    continue;
                }
                let mut o = rdil_json::object();
                o.set("line", r.into());
                for f in ["condition", "hitCondition", "logMessage"] {
                    if b.has(f) {
                        o.set(f, b.get(f).clone());
                    }
                }
                bps.push(o);
                req.asked[k].1[part] = Some(n);
                n += 1;
            }
            let mut a = rdil_json::object();
            let mut src = rdil_json::object();
            src.set("path", rs.as_str().into());
            a.set("source", src);
            a.set("breakpoints", bps);
            self.request_internal("setBreakpoints", a, Internal::Breakpoints { client_seq, part });
        }
        self.bp_requests.insert(client_seq, req);
    }

    fn finish_breakpoints(&mut self, client_seq: i64) {
        let Some(req) = self.bp_requests.get(&client_seq) else { return };
        if req.answers.iter().any(Option::is_none) {
            return;
        }
        let req = self.bp_requests.remove(&client_seq).expect("present");
        let mut bps = rdil_json::array();
        for (line, per_part) in &req.asked {
            let mut verified = false;
            let mut ids = Vec::new();
            let mut message = String::new();
            for (part, idx) in per_part.iter().enumerate() {
                let Some(i) = idx else { continue };
                let b = req.answers[part].as_ref().expect("answered").get("body").get("breakpoints").at(*i).clone();
                verified |= b.get("verified").to_bool(false);
                if b.has("id") {
                    ids.push(b.get("id").to_int(0));
                }
                if message.is_empty() {
                    message = b.get("message").to_str("").to_string();
                }
            }
            for id in &ids {
                self.bp_places.insert(*id, (req.dil_path.clone(), *line));
            }
            let mut o = rdil_json::object();
            if let Some(id) = ids.first() {
                o.set("id", (*id).into());
            }
            o.set("verified", verified.into());
            o.set("line", (*line).into());
            let mut src = rdil_json::object();
            src.set("path", req.dil_path.as_str().into());
            o.set("source", src);
            if !verified {
                o.set("message", if per_part.iter().all(Option::is_none) { "no statement on or just after this line".to_string() } else { message }.into());
            }
            bps.push(o);
        }
        let mut body = rdil_json::object();
        body.set("breakpoints", bps);
        let creq = req.client_req;
        self.respond_client(&creq, body, true, "");
    }

    // -- adapter -> client -----------------------------------------------------------------

    fn on_adapter(&mut self, mut m: Value) {
        match m.get("type").to_str("") {
            "response" => {
                let rseq = m.get("request_seq").to_int(0);
                if let Some(what) = self.internal.remove(&rseq) {
                    self.internal_answer(what, m);
                    return;
                }
                let (command, args) = self.pending.remove(&rseq).unwrap_or_default();
                match command.as_str() {
                    "stackTrace" => self.rewrite_stack(&mut m),
                    "scopes" => {
                        let frame = args.get("frameId").to_int(-1);
                        if self.frames.get(&frame).is_some_and(|f| f.1.is_some()) {
                            for s in m.get("body").get("scopes").elements() {
                                self.scopes.insert(s.get("variablesReference").to_int(0), frame);
                            }
                        }
                    }
                    "variables" => {
                        let r = args.get("variablesReference").to_int(0);
                        if let Some(&frame) = self.scopes.get(&r) {
                            let renames: Vec<(String, String)> = self.frame_locals(frame);
                            if !renames.is_empty() {
                                let vars = m.entry("body").entry("variables");
                                if let Value::Array(list) = vars {
                                    for v in list.iter_mut() {
                                        let n = v.get("name").to_str("").to_string();
                                        if let Some((_, dil)) = renames.iter().find(|(rust, _)| *rust == n) {
                                            v.set("name", dil.as_str().into());
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
                self.send_client(&m);
            }
            "event" => {
                let event = m.get("event").to_str("").to_string();
                match event.as_str() {
                    "stopped" => {
                        let thread = m.get("body").get("threadId").to_int(0);
                        let reason = m.get("body").get("reason").to_str("").to_string();
                        // a new stop: the frames and scopes of the last are gone
                        self.frames.clear();
                        self.scopes.clear();
                        self.top = None;
                        if reason == "step" && self.stepping.contains_key(&thread) {
                            let mut a = rdil_json::object();
                            a.set("threadId", thread.into());
                            a.set("startFrame", 0.into());
                            a.set("levels", 1.into());
                            self.request_internal("stackTrace", a, Internal::StepCheck { thread });
                            return;
                        }
                        self.stepping.remove(&thread);
                        self.send_client(&m);
                    }
                    "breakpoint" => {
                        let id = m.get("body").get("breakpoint").get("id").to_int(-1);
                        if let Some((dil, line)) = self.bp_places.get(&id).cloned() {
                            let b = m.entry("body").entry("breakpoint");
                            b.set("line", line.into());
                            let mut src = rdil_json::object();
                            src.set("path", dil.as_str().into());
                            b.set("source", src);
                        }
                        self.send_client(&m);
                    }
                    _ => self.send_client(&m),
                }
            }
            _ => self.send_client(&m),
        }
    }

    fn internal_answer(&mut self, what: Internal, m: Value) {
        match what {
            Internal::Drop => {}
            Internal::Breakpoints { client_seq, part } => {
                if let Some(req) = self.bp_requests.get_mut(&client_seq) {
                    req.answers[part] = Some(m);
                }
                self.finish_breakpoints(client_seq);
            }
            Internal::StepCheck { thread } => {
                let top = m.get("body").get("stackFrames").at(0).clone();
                let path = top.get("source").get("path").to_str("").to_string();
                let line = top.get("line").to_int(0) as u32;
                let name = top.get("name").to_str("").to_string();
                let Some(st) = self.stepping.get_mut(&thread) else { return };
                st.tries += 1;
                let rk = key(&path);
                let in_generated = self.maps.for_rs(&path).is_some();
                let now = self.maps.for_rs(&path).and_then(|map| map.dil_line(line));
                let same_statement = now.is_some_and(|d| rk == st.from.0 && d == st.from.1 && name == st.from.2);
                let scaffolding = in_generated && now.is_none();
                if (same_statement || scaffolding) && st.tries < 400 {
                    let (cmd, args) = (st.command.clone(), st.args.clone());
                    // (a step into the scaffolding goes on with `next`: what it calls is the
                    // runtime's)
                    let cmd = if scaffolding { "next".to_string() } else { cmd };
                    self.next_seq += 1;
                    let seq = self.next_seq;
                    let mut req = rdil_json::object();
                    req.set("seq", seq.into());
                    req.set("type", "request".into());
                    req.set("command", cmd.as_str().into());
                    req.set("arguments", args);
                    // (its answer is the proxy's own: dropped)
                    self.internal.insert(seq, Internal::Drop);
                    self.send_adapter(&req);
                    return;
                }
                self.stepping.remove(&thread);
                let mut ev = rdil_json::object();
                ev.set("seq", 0.into());
                ev.set("type", "event".into());
                ev.set("event", "stopped".into());
                let mut b = rdil_json::object();
                b.set("reason", "step".into());
                b.set("threadId", thread.into());
                b.set("allThreadsStopped", true.into());
                ev.set("body", b);
                self.send_client(&ev);
            }
        }
    }

    /// The top frame of a thread as the client last saw it: (.rs key, .dil line, frame
    /// name). (A client asks for the stack of the thread it then steps.)
    fn top_place(&self, _thread: i64) -> Option<(String, u32, String)> {
        self.top.clone()
    }

    fn rewrite_stack(&mut self, m: &mut Value) {
        let frames = m.entry("body").entry("stackFrames");
        let Value::Array(list) = frames else { return };
        let mut first = true;
        for f in list.iter_mut() {
            let id = f.get("id").to_int(0);
            let path = f.get("source").get("path").to_str("").to_string();
            let line = f.get("line").to_int(0) as u32;
            let name = f.get("name").to_str("").to_string();
            let Some(map) = self.maps.for_rs(&path) else {
                first = false;
                continue;
            };
            let rk = key(&map.rs);
            let body = map.bodies.iter().position(|b| b.rust == crate::dilmap::bare_function_name(&name) || crate::dilmap::bare_function_name(&name).ends_with(&format!("::{}", b.rust)));
            match map.dil_line(line) {
                Some(d) => {
                    if first {
                        self.top = Some((rk.clone(), d, name.clone()));
                    }
                    let shown = match body.map(|b| &map.bodies[b]) {
                        Some(b) => format!("{}  [{}]", b.name, b.component),
                        None => match map.binding_at(d) {
                            Some((c, bname)) => format!("binding {bname}  [{c}]"),
                            None => name.clone(),
                        },
                    };
                    let file = std::path::Path::new(&map.source).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let mut src = rdil_json::object();
                    src.set("name", file.into());
                    src.set("path", map.source.as_str().into());
                    f.set("source", src);
                    f.set("line", d.into());
                    f.set("column", 1.into());
                    f.set("name", shown.into());
                    self.frames.insert(id, (rk, body));
                }
                None => {
                    // the generated scaffolding around the DIL code: kept, but quiet
                    f.set("presentationHint", "subtle".into());
                    if first {
                        self.top = None;
                    }
                }
            }
            first = false;
        }
    }

    /// (rust, dil) names of a mapped frame's locals.
    fn frame_locals(&self, frame: i64) -> Vec<(String, String)> {
        let Some((rk, Some(b))) = self.frames.get(&frame) else { return Vec::new() };
        let Some(map) = self.maps.for_rs(rk) else { return Vec::new() };
        map.bodies[*b].locals.iter().map(|l| (l.rust.clone(), l.name.clone())).collect()
    }

    fn local_rust_name(&self, frame: i64, name: &str) -> Option<String> {
        self.frame_locals(frame).into_iter().find(|(_, d)| d == name).map(|(r, _)| r)
    }

    /// An expression written with DIL's names, in Rust's for LLDB: a local or a parameter
    /// of the frame's body, and a property of its component (through `self`).
    fn rust_expression(&self, frame: i64, expr: &str) -> Option<String> {
        let (rk, body) = self.frames.get(&frame)?;
        let map = self.maps.for_rs(rk)?;
        let locals: Vec<(String, String)> = body.map(|b| map.bodies[b].locals.iter().map(|l| (l.name.clone(), l.rust.clone())).collect()).unwrap_or_default();
        let comp = body.map(|b| map.bodies[b].component.clone());
        let props: Vec<(String, String)> = map.components.iter().filter(|c| Some(&c.name) == comp.as_ref()).flat_map(|c| c.props.iter().map(|p| (p.name.clone(), p.rust.clone()))).collect();
        let mut out = String::new();
        let mut changed = false;
        let b = expr.as_bytes();
        let mut i = 0;
        let mut in_str = false;
        while i < b.len() {
            let c = b[i];
            if c == b'"' {
                in_str = !in_str;
            }
            if !in_str && (c.is_ascii_alphabetic() || c == b'_') && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b'.' || b[i - 1] == b'>')) {
                let st = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let w = &expr[st..i];
                if let Some((_, r)) = locals.iter().find(|(d, _)| d == w) {
                    out.push_str(r);
                    changed = true;
                } else if let Some((_, r)) = props.iter().find(|(d, _)| d == w) {
                    out.push_str(&format!("self->{r}"));
                    changed = true;
                } else {
                    out.push_str(w);
                }
                continue;
            }
            out.push(c as char);
            i += 1;
        }
        changed.then_some(out)
    }
}

/// Runs the proxy until either side ends. The exit code.
pub fn run(opt: Options) -> i32 {
    let mut child = match Command::new(&opt.lldb_dap).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("rdil-dap: cannot start {}: {e}", opt.lldb_dap.display());
            return 2;
        }
    };
    let adapter_in = child.stdin.take().expect("piped");
    let adapter_out = child.stdout.take().expect("piped");
    let (tx, rx) = mpsc::channel::<Msg>();
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut r = BufReader::new(std::io::stdin().lock());
            while let Some(v) = read_message(&mut r) {
                if tx.send(Msg::Client(v)).is_err() {
                    return;
                }
            }
            let _ = tx.send(Msg::ClientGone);
        });
    }
    std::thread::spawn(move || {
        let mut r = BufReader::new(adapter_out);
        while let Some(v) = read_message(&mut r) {
            if tx.send(Msg::Adapter(v)).is_err() {
                return;
            }
        }
        let _ = tx.send(Msg::AdapterGone);
    });
    let trace = opt.trace.as_ref().and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
    let mut p = Proxy {
        opt,
        adapter_in,
        child,
        maps: DilMaps::default(),
        next_seq: INTERNAL_BASE,
        internal: BTreeMap::new(),
        bp_requests: BTreeMap::new(),
        bp_places: BTreeMap::new(),
        pending: BTreeMap::new(),
        frames: BTreeMap::new(),
        scopes: BTreeMap::new(),
        stepping: BTreeMap::new(),
        trace,
        top: None,
    };
    for msg in rx {
        match msg {
            Msg::Client(v) => p.on_client(v),
            Msg::Adapter(v) => p.on_adapter(v),
            Msg::ClientGone => {
                let _ = p.child.kill();
                break;
            }
            Msg::AdapterGone => break,
        }
    }
    let _ = p.child.wait();
    0
}
