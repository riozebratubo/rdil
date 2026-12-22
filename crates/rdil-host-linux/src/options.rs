//! The command line (DIL's dil_app_linux.cpp parse_args): what an app takes, the tests'
//! switches included.

#[derive(Clone, Debug)]
pub struct Options {
    /// --log: also write $XDG_STATE_HOME/<id>/logs
    pub log_file: bool,
    /// --hidden: never show the window (tests)
    pub hidden: bool,
    /// --renderer vulkan (or DIL_RENDERER=vulkan)
    pub vulkan: bool,
    /// --backend wayland|x11
    pub backend: String,
    /// --shot <file.bmp>: write the first settled frame and exit
    pub shot: String,
    pub shot_frames: i32,
    /// --shot-delay <ms>: not before this long
    pub shot_delay: i32,
    /// --click x,y: window px, one every few frames (tests)
    pub clicks: Vec<(f32, f32)>,
    /// --hover x,y: the pointer moved there, no button (tests)
    pub hovers: Vec<(f32, f32)>,
    /// --log-input
    pub log_input: bool,
    /// --lose-device <n>: the device fails on frame n (tests recovery)
    pub lose_at: i32,
    pub no_incremental_layout: bool,
    pub check_layout: bool,
    /// --install-desktop / --uninstall-desktop: the launcher entry, then exit
    pub install_desktop: bool,
    pub uninstall_desktop: bool,
    /// a file on the command line (open-with)
    pub open_arg: String,
}

impl Default for Options {
    fn default() -> Options {
        Options { log_file: false, hidden: false, vulkan: false, backend: String::new(), shot: String::new(), shot_frames: 6, shot_delay: 0, clicks: Vec::new(), hovers: Vec::new(), log_input: false, lose_at: 0, no_incremental_layout: false, check_layout: false, install_desktop: false, uninstall_desktop: false, open_arg: String::new() }
    }
}

/// "120,48.5": two numbers with a comma between.
fn two_numbers(s: &str) -> Option<(f32, f32)> {
    let (a, b) = s.split_once(',')?;
    // (the C library's parser: std's brings 10 KB of tables, D71)
    Some((rdil_sys::parse_f32(a.trim())?, rdil_sys::parse_f32(b.trim())?))
}

/// A file:// URI as its path, percent-decoded; anything else as it is.
pub fn path_of(arg: &str) -> String {
    let Some(rest) = arg.strip_prefix("file://") else { return arg.to_string() };
    // "file://host/path": the host is this one
    let rest = &rest[rest.find('/').unwrap_or(0)..];
    let b = rest.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse() -> Options {
    let mut o = parse_from(std::env::args().skip(1));
    if std::env::var("DIL_RENDERER").is_ok_and(|v| v == "vulkan") {
        o.vulkan = true;
    }
    o
}

pub fn parse_from(args: impl Iterator<Item = String>) -> Options {
    let mut o = Options::default();
    let args: Vec<String> = args.collect();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).cloned();
        let mut take = || {
            i += 1;
            next.clone().unwrap_or_default()
        };
        match a {
            "--log" => o.log_file = true,
            "--hidden" => o.hidden = true,
            "--renderer" if next.is_some() => o.vulkan = take() == "vulkan",
            "--backend" if next.is_some() => o.backend = take(),
            "--shot" if next.is_some() => o.shot = take(),
            "--shot-frames" if next.is_some() => o.shot_frames = take().parse().unwrap_or(6),
            "--shot-delay" if next.is_some() => o.shot_delay = take().parse().unwrap_or(0),
            "--click" if next.is_some() => o.clicks.extend(two_numbers(&take())),
            "--hover" if next.is_some() => o.hovers.extend(two_numbers(&take())),
            "--log-input" => {
                o.log_input = true;
                o.log_file = true;
            }
            "--lose-device" if next.is_some() => o.lose_at = take().parse().unwrap_or(0),
            "--no-incremental-layout" => o.no_incremental_layout = true,
            "--check-layout" => o.check_layout = true,
            "--install-desktop" => o.install_desktop = true,
            "--uninstall-desktop" => o.uninstall_desktop = true,
            // the opt-in modules' launches (a timer's, a notification's): their value is theirs to
            // read (std::env::args), not a file to open
            "--dil-notify-tap" | "--dil-notify-due" | "--dil-task" | "--dil-task-data" | "--dil-task-tag" | "--dil-alarm" if next.is_some() => {
                take();
            }
            _ if !a.starts_with('-') && !a.is_empty() => o.open_arg = path_of(a),
            _ => {}
        }
        i += 1;
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches() {
        let o = parse_from(["--shot", "a.bmp", "--click", "10,20.5", "--renderer", "vulkan", "file:///tmp/a%20b.epub"].iter().map(|s| s.to_string()));
        assert_eq!(o.shot, "a.bmp");
        assert_eq!(o.clicks, vec![(10.0, 20.5)]);
        assert!(o.vulkan);
        assert_eq!(o.open_arg, "/tmp/a b.epub");
    }
}
