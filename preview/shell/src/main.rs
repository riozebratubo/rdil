//! rdil-preview, the preview's shell (DECISIONS D68, D72; DIL's dil-preview less what
//! moved into the reload DLL): the window, the file watcher and the rebuild. Everything
//! else -- the runtime, the previewed screens, the panel -- is the world in the reload DLL
//! (preview/world), reached through the C calls of rdil-preview-abi.
//!
//!     rdil-preview [--world <the world's library>] [<component>|<file.dil>] [options]
//!
//! tools/preview.ps1 (preview.sh on Linux and the Mac) builds both for an app and starts this; the app's files reach the
//! world's build script through the environment (RDIL_PREVIEW_FILES and the rest), which a
//! rebuild here inherits. Saving a watched file (or F5, or the panel's button) runs
//! `cargo build -p rdil-preview-world` again; a build that succeeds swaps the new DLL in
//! (the old world's handover carried across), one that fails leaves the old world running
//! and tells it what the compiler said.

#![cfg_attr(not(any(windows, target_os = "linux", target_os = "macos")), allow(dead_code))]

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as sys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as sys;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Instant, SystemTime};

/// The files a save of which reloads: the app's .dil files and every .dil beside them.
fn watch_list() -> Vec<PathBuf> {
    let files: Vec<PathBuf> = std::env::var("RDIL_PREVIEW_FILES").unwrap_or_default().split('|').filter(|s| !s.trim().is_empty()).map(|s| PathBuf::from(s.trim())).collect();
    let mut out: Vec<PathBuf> = Vec::new();
    for f in &files {
        let Some(dir) = f.parent() else { continue };
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "dil" || x == "req" || x == "qry" || x == "nav") && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
        if !out.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// The workspace (the repository), where the world is built.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Built the way the shell was: release when it is a release build.
fn release() -> bool {
    std::env::current_exe().ok().is_some_and(|e| e.components().any(|c| c.as_os_str() == "release"))
}

/// The command line: the shell's own `--world`, the rest packed for the world.
struct Args {
    list: Vec<String>,
    built: PathBuf,
    watching: bool,
    /// a run that ends by itself: nothing is watched
    one_shot: bool,
}

impl Args {
    fn read(library: &str) -> Args {
        let mut list: Vec<String> = std::env::args().skip(1).collect();
        let mut built = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(library))).unwrap_or_default();
        if let Some(i) = list.iter().position(|a| a == "--world") {
            if let Some(p) = list.get(i + 1) {
                built = PathBuf::from(p);
            }
            list.drain(i..(i + 2).min(list.len()));
        }
        let watching = !list.iter().any(|a| a == "--no-watch");
        let one_shot = list.iter().any(|a| a == "--shot" || a == "--list" || a == "-h" || a == "--help");
        Args { list, built, watching, one_shot }
    }

    /// The arguments as UTF-8, each ended by a NUL.
    fn packed(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for a in &self.list {
            out.extend_from_slice(a.as_bytes());
            out.push(0);
        }
        out
    }

    /// `--name value`
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    fn value(&self, name: &str) -> Option<&str> {
        self.list.windows(2).find(|a| a[0] == name).map(|a| a[1].as_str())
    }
}

/// What a finished rebuild gave.
enum Built {
    /// a copy of the new library, and when its build started
    Ready(PathBuf, Instant),
    /// what the compiler said
    Failed(String),
}

/// The watched files and the rebuild of the world.
struct Builder {
    /// the library cargo writes, copied before it is loaded (a loaded one cannot be
    /// replaced, and glibc does not read a path it holds again)
    built: PathBuf,
    copies: PathBuf,
    seq: u32,
    watching: bool,
    watch: Vec<(PathBuf, Option<SystemTime>)>,
    last_look: Instant,
    dirty_at: Option<Instant>,
    build: Option<(Child, Instant)>,
    /// the world's feature the run needs ("gl" on Windows' --renderer gl)
    feature: Option<&'static str>,
}

impl Builder {
    fn new(args: &Args, feature: Option<&'static str>) -> Builder {
        let copies = args.built.parent().map_or_else(|| PathBuf::from("."), |d| d.join("preview-reload"));
        // copies an earlier run left behind (it was killed), out of the way
        if let Ok(rd) = std::fs::read_dir(&copies) {
            for e in rd.flatten() {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let watch = if args.one_shot { Vec::new() } else { watch_list().into_iter().map(|p| (p.clone(), mtime(&p))).collect() };
        Builder { built: args.built.clone(), copies, seq: 0, watching: args.watching, watch, last_look: Instant::now(), dirty_at: None, build: None, feature }
    }

    /// A copy of the built library, under a name of its own.
    fn copy_built(&mut self) -> Result<PathBuf, String> {
        self.seq += 1;
        let _ = std::fs::create_dir_all(&self.copies);
        let ext = self.built.extension().map_or_else(String::new, |e| e.to_string_lossy().into_owned());
        let to = self.copies.join(format!("ui_{}_{}.{ext}", std::process::id(), self.seq));
        std::fs::copy(&self.built, &to).map_err(|e| format!("cannot copy {} to {}: {e}", self.built.display(), to.display()))?;
        Ok(to)
    }

    /// Looks at the watched files a few times a second; true when a change has been quiet
    /// for a moment (an editor saves in more than one write) and a rebuild is due.
    fn changed(&mut self) -> bool {
        if !self.watching || self.last_look.elapsed().as_millis() < 250 {
            return false;
        }
        self.last_look = Instant::now();
        let mut changed = false;
        for (p, at) in &mut self.watch {
            let now = mtime(p);
            if now != *at {
                *at = now;
                changed = true;
            }
        }
        if changed {
            self.dirty_at = Some(Instant::now());
        }
        if let Some(t) = self.dirty_at
            && t.elapsed().as_millis() >= 300
            && self.build.is_none()
        {
            self.dirty_at = None;
            return true;
        }
        false
    }

    /// `cargo build -p rdil-preview-world`, its output kept for a failure. True when one
    /// started.
    fn rebuild(&mut self) -> bool {
        if self.build.is_some() {
            return false;
        }
        let mut cmd = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cmd.current_dir(workspace()).args(["build", "-p", "rdil-preview-world", "--message-format", "short"]);
        if release() {
            cmd.arg("--release");
        }
        if let Some(f) = self.feature {
            cmd.args(["--features", f]);
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        println!("rdil-preview: rebuilding...");
        match cmd.spawn() {
            Ok(child) => {
                self.build = Some((child, Instant::now()));
                true
            }
            Err(e) => {
                println!("rdil-preview: cannot run cargo: {e}");
                false
            }
        }
    }

    /// The rebuild running, once it is over.
    fn finished(&mut self) -> Option<Built> {
        let (child, started) = self.build.as_mut()?;
        let Ok(Some(_)) = child.try_wait() else { return None };
        let started = *started;
        let (child, _) = self.build.take()?;
        let (ok, log) = match child.wait_with_output() {
            Ok(o) => (o.status.success(), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))),
            Err(e) => (false, format!("cargo: {e}")),
        };
        if !ok {
            // what the compiler said, without cargo's own progress lines
            let said: Vec<&str> = log.lines().filter(|l| !l.trim_start().starts_with("Compiling") && !l.trim_start().starts_with("Building")).collect();
            let text = said.join("\n");
            println!("rdil-preview: the build failed:\n{text}");
            return Some(Built::Failed(text));
        }
        match self.copy_built() {
            Ok(p) => Some(Built::Ready(p, started)),
            Err(e) => {
                println!("rdil-preview: {e}");
                None
            }
        }
    }

    /// The run is over: no rebuild is left running.
    fn end(&mut self) {
        if let Some((mut child, _)) = self.build.take() {
            let _ = child.kill();
        }
    }
}

fn main() -> std::process::ExitCode {
    sys::run()
}
