//! The shell on Windows: its HWND, whose messages go to the world, and the frame loop.

use super::*;
use rdil_preview_abi as abi;
use rdil_sys::dylib::Library;
use rdil_sys::win::{self as w, Hwnd, Msg, Reply};
use std::cell::RefCell;

const CLASS: &str = "rdil-preview";

/// A loaded world: the DLL and its calls.
struct Loaded {
    start: abi::StartFn,
    message: abi::MessageFn,
    frame: abi::FrameFn,
    stop: abi::StopFn,
    note: abi::NoteFn,
    take_request: abi::TakeRequestFn,
    path: PathBuf,
    // last: the calls above point into it
    _lib: Library,
}

impl Loaded {
    fn load(path: &Path) -> Result<Loaded, String> {
        let lib = Library::load(&path.to_string_lossy()).map_err(|e| format!("cannot load {} (error {e})", path.display()))?;
        let sym = |n: &str| lib.symbol(n).ok_or_else(|| format!("{} has no {n}", path.display()));
        // SAFETY: the world DLL exports these names with the signatures rdil-preview-abi
        // gives them (both crates are built from the same source tree, and the handover
        // carries a version); the pointers are kept with the Library that owns them.
        unsafe {
            Ok(Loaded {
                start: std::mem::transmute::<*mut core::ffi::c_void, abi::StartFn>(sym("rdil_world_start")?),
                message: std::mem::transmute::<*mut core::ffi::c_void, abi::MessageFn>(sym("rdil_world_message")?),
                frame: std::mem::transmute::<*mut core::ffi::c_void, abi::FrameFn>(sym("rdil_world_frame")?),
                stop: std::mem::transmute::<*mut core::ffi::c_void, abi::StopFn>(sym("rdil_world_stop")?),
                note: std::mem::transmute::<*mut core::ffi::c_void, abi::NoteFn>(sym("rdil_world_note")?),
                take_request: std::mem::transmute::<*mut core::ffi::c_void, abi::TakeRequestFn>(sym("rdil_world_take_request")?),
                path: path.to_path_buf(),
                _lib: lib,
            })
        }
    }

    fn note(&self, kind: u32, text: &str) {
        // SAFETY: the world's call, with bytes alive for it.
        unsafe { (self.note)(kind, text.as_ptr(), text.len()) };
    }
}

thread_local! {
    /// The world the window's messages go to. Borrowed only to copy the call out: a call
    /// into the world may send the window messages, which come back here.
    static WORLD: RefCell<Option<abi::MessageFn>> = const { RefCell::new(None) };
}

fn wnd_proc(m: &mut Msg) -> Reply {
    if let Some(msg_fn) = WORLD.with(|x| *x.borrow()) {
        let mut result = 0isize;
        // SAFETY: the world's call, with this procedure's own message.
        if unsafe { msg_fn(m.hwnd().0, m.msg(), m.wp(), m.lp(), &mut result) } != 0 {
            return Reply::Value(result);
        }
    }
    if m.msg() == w::WM_DESTROY {
        w::post_quit(0);
        return Reply::Value(0);
    }
    Reply::Default
}

struct Shell {
    hwnd: Hwnd,
    args: Vec<u8>,
    world: Option<Loaded>,
    builder: Builder,
}

impl Shell {
    /// The world in `path` started; Err with the exit code it refused with.
    fn start(&mut self, path: &Path, handover: Option<&abi::Handover>) -> Result<(), i32> {
        let l = Loaded::load(path).map_err(|e| {
            println!("rdil-preview: {e}");
            1
        })?;
        WORLD.with(|x| *x.borrow_mut() = Some(l.message));
        let h = handover.map_or(std::ptr::null(), |h| h as *const abi::Handover);
        // SAFETY: the world's call; the arguments and the handover are alive for it.
        let rc = unsafe { (l.start)(self.hwnd.0, self.args.as_ptr(), self.args.len(), h) };
        if rc != abi::STARTED {
            WORLD.with(|x| *x.borrow_mut() = None);
            return Err(rc);
        }
        l.note(abi::NOTE_WATCHING, &self.builder.watch.len().to_string());
        l.note(abi::NOTE_WATCH_ON, if self.builder.watching { "1" } else { "0" });
        self.world = Some(l);
        Ok(())
    }

    /// The world let go of; its handover when asked for.
    fn stop(&mut self, keep: bool) -> Option<Box<abi::Handover>> {
        let l = self.world.take()?;
        WORLD.with(|x| *x.borrow_mut() = None);
        let mut h = keep.then(|| Box::new(abi::Handover::empty()));
        let p = h.as_mut().map_or(std::ptr::null_mut(), |b| &mut **b as *mut abi::Handover);
        // SAFETY: the world's call; the handover is ours and alive for it.
        unsafe { (l.stop)(p) };
        let path = l.path.clone();
        drop(l);
        let _ = std::fs::remove_file(&path);
        h
    }

    fn rebuild(&mut self) {
        if self.builder.rebuild()
            && let Some(l) = &self.world
        {
            l.note(abi::NOTE_BUILDING, "");
        }
    }

    /// The rebuild running: when it is over, the new world swapped in, or the old one told
    /// what failed.
    fn poll_build(&mut self) {
        let (copy, started) = match self.builder.finished() {
            Some(Built::Ready(copy, started)) => (copy, started),
            Some(Built::Failed(text)) => {
                if let Some(l) = &self.world {
                    l.note(abi::NOTE_BUILD_FAILED, &text);
                }
                return;
            }
            None => return,
        };
        let old = self.world.as_ref().map(|l| l.path.clone());
        let handover = self.stop(true);
        match self.start(&copy, handover.as_deref()) {
            Ok(()) => println!("rdil-preview: reloaded in {:.1} s", started.elapsed().as_secs_f64()),
            Err(rc) => {
                println!("rdil-preview: the new build would not start ({rc}); the last one again");
                if let Some(old) = old
                    && std::fs::copy(&self.builder.built, &old).is_ok()
                {
                    let _ = self.start(&old, handover.as_deref());
                }
            }
        }
    }

    fn requests(&mut self) {
        let Some(l) = &self.world else { return };
        // SAFETY: the world's call.
        let r = unsafe { (l.take_request)() };
        if r & abi::REQUEST_TOGGLE_WATCH != 0 {
            self.builder.watching = !self.builder.watching;
            l.note(abi::NOTE_WATCH_ON, if self.builder.watching { "1" } else { "0" });
        }
        if r & abi::REQUEST_RELOAD != 0 {
            self.rebuild();
        }
    }
}

pub fn run() -> std::process::ExitCode {
    let args = Args::read("rdil_preview_world.dll");
    let gl = args.value("--renderer") == Some("gl");

    // real pixels, whatever the monitor's scaling: the simulated density decides sizes,
    // and a screenshot comes back the size it was drawn
    w::enable_dpi_awareness();
    w::register_class(CLASS, wnd_proc, w::ClassOptions { exe_icon: true, own_dc: true, double_clicks: false });
    // made hidden; the world sizes it to the device beside the panel and shows it
    let Some(hwnd) = w::create_window(0, CLASS, "rdil-preview", w::WS_OVERLAPPEDWINDOW, w::CW_USEDEFAULT, w::CW_USEDEFAULT, 1280, 800, Hwnd::default()) else {
        println!("rdil-preview: cannot make a window");
        return std::process::ExitCode::from(1);
    };
    let builder = Builder::new(&args, gl.then_some("gl"));
    let mut sh = Shell { hwnd, args: args.packed(), world: None, builder };
    let first = match sh.builder.copy_built() {
        Ok(p) => p,
        Err(e) => {
            println!("rdil-preview: {e} (build it first: tools/preview.ps1)");
            return std::process::ExitCode::from(1);
        }
    };
    if let Err(rc) = sh.start(&first, None) {
        let _ = std::fs::remove_file(&first);
        w::destroy_window(hwnd);
        return std::process::ExitCode::from(rc.clamp(0, 255) as u8);
    }
    if !sh.builder.watch.is_empty() && sh.builder.watching {
        println!("rdil-preview: watching {} file(s); save one to reload", sh.builder.watch.len());
    }

    let code;
    'run: loop {
        while let Some(q) = w::pump_one() {
            if let Some(c) = q {
                code = c;
                break 'run;
            }
        }
        if w::is_iconic(hwnd) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        } else if let Some(l) = &sh.world {
            // SAFETY: the world's call.
            let rc = unsafe { (l.frame)() };
            if rc != abi::FRAME_GO_ON {
                code = rc;
                break 'run;
            }
        }
        sh.requests();
        if sh.builder.changed() {
            sh.rebuild();
        }
        sh.poll_build();
    }
    sh.stop(false);
    sh.builder.end();
    w::destroy_window(hwnd);
    std::process::ExitCode::from(code.clamp(0, 255) as u8)
}
