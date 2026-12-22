//! The device's face (dil_preview.cpp's font_dir .. rebuild_dev_face): what the phone
//! measures and draws with, pulled off it with adb into the font folder and named as
//! Android names its files, so the preview's text wraps where the phone's does. With no
//! such file the preview draws with Windows' faces and says the metrics differ.
//!
//! The font folder is RDIL_PREVIEW_FONT_DIR, else DIL's preview's (`build/preview` at the
//! repository's root), so a face DIL's preview pulled is found here too.

use crate::presets::PRESETS;
use rdil_render::font::{FaceId, Fonts};
use std::path::Path;

/// Where the faces pulled off devices are kept.
pub fn font_dir() -> String {
    if let Ok(d) = std::env::var("RDIL_PREVIEW_FONT_DIR")
        && !d.is_empty()
    {
        return d;
    }
    // rdil's own build/preview (from-dil/tools/dil-v3/pull-font.ps1 puts the font there)
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let d = repo.join("build").join("preview");
    std::fs::canonicalize(&d).map_or_else(|_| d.to_string_lossy().into_owned(), |p| strip_verbatim(&p.to_string_lossy()))
}

fn strip_verbatim(p: &str) -> String {
    p.strip_prefix(r"\\?\").unwrap_or(p).to_string()
}

fn exists(p: &str) -> bool {
    Path::new(p).is_file()
}

/// This preset's face, whether or not it is there yet.
pub fn font_file_for(preset: usize) -> String {
    let name = PRESETS[preset].font;
    format!("{}/{}", font_dir(), if name.is_empty() { "Roboto-Regular.ttf" } else { name })
}

/// The face's state: what file, whether it is the device's, what the last pull said.
#[derive(Debug, Default)]
pub struct DeviceFont {
    /// --font, which overrides every preset
    pub cli: String,
    /// --serial, for the pull
    pub serial: String,
    /// --no-font-pull turns it off
    pub may_pull: bool,
    pub path: String,
    /// the preset `path` was resolved for
    pub resolved_for: Option<usize>,
    pub pull_tried: String,
    pub pull_note: String,
    /// the file the face was last read from
    pub loaded: Option<String>,
    pub face: FaceId,
    pub fallback: bool,
}

impl DeviceFont {
    /// adb, through DIL's script that knows which faces to try (tools/dil-v3/pull-font.ps1).
    /// Blocking: about a second, once.
    #[cfg(windows)]
    pub fn pull(&mut self, preset: usize) -> bool {
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../from-dil/tools/dil-v3/pull-font.ps1");
        let p = &PRESETS[preset];
        let serial = if self.serial.is_empty() { p.serial } else { self.serial.as_str() };
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script).arg("-Out").arg(font_dir()).arg("-Name").arg(if p.font.is_empty() { "Roboto-Regular.ttf" } else { p.font });
        if !serial.is_empty() {
            cmd.arg("-Serial").arg(serial);
        }
        println!("rdil-preview: pulling {} with {}", p.font, script.display());
        let ok = cmd.status().is_ok_and(|s| s.success());
        self.pull_note = if ok { "pulled from the device" } else { "no device, or adb said no" }.to_string();
        ok
    }

    /// `adb pull` of the preset's face from the phone's /system/fonts. Blocking: about a
    /// second, once.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub fn pull(&mut self, preset: usize) -> bool {
        let p = &PRESETS[preset];
        let name = if p.font.is_empty() { "Roboto-Regular.ttf" } else { p.font };
        let serial = if self.serial.is_empty() { p.serial } else { self.serial.as_str() };
        let _ = std::fs::create_dir_all(font_dir());
        let mut cmd = std::process::Command::new("adb");
        if !serial.is_empty() {
            cmd.args(["-s", serial]);
        }
        cmd.arg("pull").arg(format!("/system/fonts/{name}")).arg(font_file_for(preset)).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        println!("rdil-preview: pulling {name} with adb");
        let ok = cmd.status().is_ok_and(|s| s.success());
        self.pull_note = if ok { "pulled from the device" } else { "no device, or adb said no" }.to_string();
        ok
    }

    /// The face for the preset: --font wins, then RDIL_PREVIEW_FONT, then the file pulled
    /// for this preset, then one fetched now, then one beside the exe. Empty: Windows'.
    pub fn resolve(&mut self, preset: usize) {
        self.resolved_for = Some(preset);
        if !self.cli.is_empty() {
            self.path = if exists(&self.cli) { self.cli.clone() } else { String::new() };
            return;
        }
        if let Ok(env) = std::env::var("RDIL_PREVIEW_FONT")
            && exists(&env)
        {
            self.path = env;
            return;
        }
        let want = font_file_for(preset);
        if exists(&want) {
            self.path = want;
            return;
        }
        // once a file, so a device that is not attached does not make every preset wait
        if self.may_pull && self.pull_tried != want {
            self.pull_tried = want.clone();
            if self.pull(preset) && exists(&want) {
                self.path = want;
                return;
            }
        }
        let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("Roboto-Regular.ttf").to_string_lossy().into_owned())).unwrap_or_default();
        self.path = if exists(&beside) { beside } else { String::new() };
    }

    /// The face read again when its file changed: the default, the resolver that finds
    /// a family the way Android names its files, Windows' faces behind it.
    pub fn load(&mut self) {
        if self.loaded.as_deref() == Some(self.path.as_str()) {
            return;
        }
        let path = self.path.clone();
        self.face = if path.is_empty() { FaceId::NONE } else { rdil_render::font::load_file(&path) };
        self.fallback = self.face.is_none();
        self.loaded = Some(path);
        rdil_render::font::with(|fonts| {
            fonts.set_default_family("sans-serif");
            fonts.set_resolver(Some(resolve_preview_face));
            if self.face.is_some() {
                fonts.register_face("sans-serif", 400, false, self.face);
            }
        });
        // behind the device's face: the system's own for what it lacks (Hebrew, CJK, symbols)
        #[cfg(windows)]
        rdil_host_windows::desktop::use_system_fallback_fonts();
        #[cfg(target_os = "linux")]
        rdil_host_linux::fonts::use_system_fallback_fonts();
        #[cfg(target_os = "macos")]
        rdil_host_macos::fonts::use_system_fallback_fonts();
    }
}

/// A family a screen names, as the device's files are named (Roboto-Bold.ttf,
/// NotoSerif-Italic.ttf), else a Windows face of the same kind.
fn resolve_preview_face(fonts: &mut Fonts, family: &str, weight: i32, italic: bool) -> FaceId {
    if family.is_empty() {
        return FaceId::NONE;
    }
    const WEIGHTS: [(i32, &str); 9] = [(100, "Thin"), (200, "ExtraLight"), (300, "Light"), (400, "Regular"), (500, "Medium"), (600, "SemiBold"), (700, "Bold"), (800, "ExtraBold"), (900, "Black")];
    let best = WEIGHTS.iter().min_by_key(|w| (w.0 - weight).abs()).map_or("Regular", |w| w.1);
    let fam = match family {
        "sans-serif" | "sans" => "Roboto",
        "serif" => "NotoSerif",
        "monospace" | "mono" => "RobotoMono",
        "sans-serif-condensed" => "RobotoCondensed",
        f => f,
    };
    let dir = font_dir();
    let it = if italic { "Italic" } else { "" };
    let mut tries = vec![format!("{dir}/{fam}-{best}{it}.ttf"), format!("{dir}/{fam}-{best}.ttf")];
    if italic {
        tries.push(format!("{dir}/{fam}-Italic.ttf"));
    }
    tries.push(format!("{dir}/{fam}-Regular.ttf"));
    for p in &tries {
        if exists(p) {
            let f = fonts.load_file(p);
            if f.is_some() {
                return f;
            }
        }
    }
    system_face(fonts, fam, weight, italic)
}

/// The system's face of the same kind, for a family the device's files have none of.
#[cfg(windows)]
fn system_face(fonts: &mut Fonts, fam: &str, weight: i32, italic: bool) -> FaceId {
    let win = match fam {
        "NotoSerif" => {
            if italic {
                "timesi.ttf"
            } else if weight >= 600 {
                "timesbd.ttf"
            } else {
                "times.ttf"
            }
        }
        "RobotoMono" => {
            if italic {
                "consolai.ttf"
            } else if weight >= 600 {
                "consolab.ttf"
            } else {
                "consola.ttf"
            }
        }
        _ => {
            if italic {
                "seguisbi.ttf"
            } else if weight >= 600 {
                "seguisb.ttf"
            } else {
                "segoeui.ttf"
            }
        }
    };
    let p = format!("C:/Windows/Fonts/{win}");
    if exists(&p) { fonts.load_file(&p) } else { FaceId::NONE }
}

#[cfg(target_os = "linux")]
fn system_face(fonts: &mut Fonts, fam: &str, weight: i32, italic: bool) -> FaceId {
    let kind = match fam {
        "NotoSerif" => "serif",
        "RobotoMono" => "monospace",
        _ => "sans-serif",
    };
    rdil_host_linux::fonts::system_face(fonts, kind, weight, italic)
}

#[cfg(target_os = "macos")]
fn system_face(fonts: &mut Fonts, fam: &str, weight: i32, italic: bool) -> FaceId {
    let kind = match fam {
        "NotoSerif" => "serif",
        "RobotoMono" => "monospace",
        _ => "sans-serif",
    };
    rdil_host_macos::fonts::system_face(fonts, kind, weight, italic)
}
