//! The engine's DAP client (DIL's dil/debugger/dap, for rdbg): rdil-dap as a child
//! process, requests with their answers' handlers, events -- everything delivered on the
//! frame thread through the context's poster, so the engine runs where the screen does.

use rdil_json::Value;
use rdil_core::post::PostHost;
use rdil_ui::Cx;
use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

type Answer = Box<dyn FnOnce(&mut Cx, &Value)>;

pub struct Client {
    child: Child,
    stdin: ChildStdin,
    seq: i64,
    waiting: BTreeMap<i64, Answer>,
    /// every message both ways, one JSON a line (RDBG_TRACE)
    trace: Option<std::fs::File>,
}

impl Client {
    /// Starts rdil-dap; its messages reach `deliver` on the frame thread.
    pub fn start(cx: &mut Cx, program: &str, args: &[String], deliver: fn(&mut Cx, Value), gone: fn(&mut Cx, String)) -> Result<Client, String> {
        let mut cmd = Command::new(program);
        cmd.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        crate::engine::ENV_OVERRIDES.with(|o| {
            for (k, v) in o.borrow().iter() {
                cmd.env(k, v);
            }
        });
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = cmd.spawn().map_err(|e| format!("{program}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let poster = cx.posted().poster();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            while let Some(v) = rdil_dap::proxy::read_message(&mut r) {
                poster.post(move |cx| deliver(cx, v));
            }
            poster.post(move |cx| gone(cx, "the debug adapter ended".into()));
        });
        let trace = std::env::var_os("RDBG_TRACE").and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok());
        Ok(Client { child, stdin, seq: 0, waiting: BTreeMap::new(), trace })
    }

    fn note(&mut self, dir: &str, v: &Value) {
        if let Some(f) = &mut self.trace {
            let _ = writeln!(f, "{{\"dir\": \"{dir}\", \"msg\": {}}}", v.dump());
        }
    }

    /// Sends a request; `then` hears its answer (success or not).
    pub fn request(&mut self, command: &str, args: Value, then: impl FnOnce(&mut Cx, &Value) + 'static) {
        self.seq += 1;
        let mut m = rdil_json::object();
        m.set("seq", self.seq.into());
        m.set("type", "request".into());
        m.set("command", command.into());
        m.set("arguments", args);
        self.waiting.insert(self.seq, Box::new(then));
        self.note("->", &m);
        rdil_dap::proxy::write_message(&mut self.stdin, &m);
    }

    /// The handler of an answer, taken out (the engine calls it without holding itself).
    pub fn take_answer(&mut self, m: &Value) -> Option<Answer> {
        self.note("<-", m);
        if m.get("type").to_str("") != "response" {
            return None;
        }
        self.waiting.remove(&m.get("request_seq").to_int(-1))
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.kill();
    }
}

/// An object from pairs.
pub fn obj(pairs: &[(&str, Value)]) -> Value {
    let mut o = rdil_json::object();
    for (k, v) in pairs {
        o.set(k, v.clone());
    }
    o
}
