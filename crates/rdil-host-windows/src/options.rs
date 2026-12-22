//! The command line (DIL's wWinMain parse_command_line): what an app takes, the tests'
//! switches included.

#[derive(Clone, Debug)]
pub struct Options {
    /// --console: attach a console for stdout/stderr and the log
    pub console: bool,
    /// --log: also write %LOCALAPPDATA%\<id>\logs
    pub log_file: bool,
    /// --warp: the software rasteriser
    pub warp: bool,
    /// --renderer gl
    pub gl: bool,
    /// --hidden: never show the window (tests)
    pub hidden: bool,
    /// --shot <file.bmp>: write the first settled frame and exit
    pub shot: String,
    pub shot_frames: i32,
    /// --click x,y: client px, one every few frames (tests)
    pub clicks: Vec<(f32, f32)>,
    /// --hover x,y: the pointer moved there, no button (tests)
    pub hovers: Vec<(f32, f32)>,
    /// --ime-sim <text>: composed in the focused editor at frame 10 (tests)
    pub ime_sim: String,
    /// --unregister: the file associations taken out, and exit
    pub unregister: bool,
    /// --log-input: touch and pen events to the log
    pub log_input: bool,
    /// --lose-device <n>: the Direct3D device fails on frame n (tests recovery)
    pub lose_at: i32,
    /// --no-incremental-layout
    pub no_incremental_layout: bool,
    /// --check-layout
    pub check_layout: bool,
    /// a file on the command line (open-with)
    pub open_arg: String,
}

impl Default for Options {
    fn default() -> Options {
        Options { console: false, log_file: false, warp: false, gl: false, hidden: false, shot: String::new(), shot_frames: 6, clicks: Vec::new(), hovers: Vec::new(), ime_sim: String::new(), unregister: false, log_input: false, lose_at: 0, no_incremental_layout: false, check_layout: false, open_arg: String::new() }
    }
}

/// "120,48.5": two numbers with a comma between.
fn two_numbers(s: &str) -> Option<(f32, f32)> {
    let (a, b) = s.split_once(',')?;
    // (the C library's parser: std's brings 10 KB of tables, D71)
    Some((rdil_sys::parse_f32(a.trim())?, rdil_sys::parse_f32(b.trim())?))
}

pub fn parse() -> Options {
    parse_from(std::env::args().skip(1))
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
            "--console" => o.console = true,
            "--log" => o.log_file = true,
            "--warp" => o.warp = true,
            "--hidden" => o.hidden = true,
            "--unregister" => o.unregister = true,
            "--renderer" if next.is_some() => o.gl = take() == "gl",
            "--shot" if next.is_some() => o.shot = take(),
            "--shot-frames" if next.is_some() => o.shot_frames = take().parse().unwrap_or(6),
            "--ime-sim" if next.is_some() => o.ime_sim = take(),
            "--click" if next.is_some() => {
                if let Some(p) = two_numbers(&take()) {
                    o.clicks.push(p);
                }
            }
            "--hover" if next.is_some() => {
                if let Some(p) = two_numbers(&take()) {
                    o.hovers.push(p);
                }
            }
            "--log-input" => {
                o.log_input = true;
                o.log_file = true;
            }
            "--no-incremental-layout" => o.no_incremental_layout = true,
            "--check-layout" => o.check_layout = true,
            "--lose-device" if next.is_some() => o.lose_at = take().parse().unwrap_or(0),
            // the opt-in modules' launches (a toast's tap, a scheduled task, an alarm): their
            // value is theirs to read (std::env::args), not a file to open
            "--dil-notify-tap" | "--dil-task" | "--dil-task-data" | "--dil-task-tag" | "--dil-download-done" | "--dil-alarm" if next.is_some() => {
                take();
            }
            _ if !a.starts_with('-') && !a.is_empty() => o.open_arg = a.to_string(),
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
        let o = parse_from(["--shot", "a.bmp", "--click", "10,20.5", "--renderer", "gl", "book.epub"].iter().map(|s| s.to_string()));
        assert_eq!(o.shot, "a.bmp");
        assert_eq!(o.clicks, vec![(10.0, 20.5)]);
        assert!(o.gl);
        assert_eq!(o.open_arg, "book.epub");
    }
}
