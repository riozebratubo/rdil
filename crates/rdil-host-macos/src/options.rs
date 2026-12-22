//! The command line (DIL's dil_app_macos.mm parse_command_line): what an app takes, the
//! tests' switches included.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// --click x,y
    Click(f32, f32),
    /// --wheel x,y,notches
    Wheel(f32, f32, f32),
}

#[derive(Clone, Debug)]
pub struct Options {
    /// --log: also write ~/Library/Logs/<id>/<id>.log
    pub log_file: bool,
    /// --hidden: never show the window (tests)
    pub hidden: bool,
    /// --renderer gl (or DIL_RENDERER=gl): Metal is the default
    pub gl: bool,
    /// --shot <file.bmp>: write the first settled frame and exit
    pub shot: String,
    pub shot_frames: i32,
    /// --shot-delay <ms>: not before this long
    pub shot_delay: i32,
    /// --click and --wheel, in the order given, one every other frame (window px)
    pub steps: Vec<Step>,
    /// --hover x,y
    pub hovers: Vec<(f32, f32)>,
    /// --menu "File/Open": the menu bar's item performed (tests)
    pub menus: Vec<String>,
    /// --log-input
    pub log_input: bool,
    /// --lose-device <n>: the device fails on frame n (tests recovery)
    pub lose_at: i32,
    pub no_incremental_layout: bool,
    pub check_layout: bool,
    /// --size WxH: the window's content in points, nothing remembered (shots)
    pub size: Option<(i32, i32)>,
    /// files named on the command line (open-with)
    pub open_args: Vec<String>,
}

impl Default for Options {
    fn default() -> Options {
        Options { log_file: false, hidden: false, gl: false, shot: String::new(), shot_frames: 6, shot_delay: 0, steps: Vec::new(), hovers: Vec::new(), menus: Vec::new(), log_input: false, lose_at: 0, no_incremental_layout: false, check_layout: false, size: None, open_args: Vec::new() }
    }
}

fn numbers(s: &str) -> Vec<f32> {
    // (the C library's parser: std's brings 10 KB of tables, D71)
    s.split(',').filter_map(|p| rdil_sys::parse_f32(p.trim())).collect()
}

pub fn parse() -> Options {
    let mut o = parse_from(std::env::args().skip(1));
    if std::env::var("DIL_RENDERER").is_ok_and(|v| v == "gl") {
        o.gl = true;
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
            "--renderer" if next.is_some() => o.gl = take() == "gl",
            "--shot" if next.is_some() => o.shot = take(),
            "--shot-frames" if next.is_some() => o.shot_frames = take().parse().unwrap_or(6),
            "--shot-delay" if next.is_some() => o.shot_delay = take().parse().unwrap_or(0),
            "--lose-device" if next.is_some() => o.lose_at = take().parse().unwrap_or(0),
            "--click" if next.is_some() => {
                if let [x, y] = numbers(&take())[..] {
                    o.steps.push(Step::Click(x, y));
                }
            }
            "--wheel" if next.is_some() => {
                if let [x, y, n] = numbers(&take())[..] {
                    o.steps.push(Step::Wheel(x, y, n));
                }
            }
            "--hover" if next.is_some() => {
                if let [x, y] = numbers(&take())[..] {
                    o.hovers.push((x, y));
                }
            }
            "--size" if next.is_some() => {
                let t = take();
                if let Some((w, h)) = t.split_once('x')
                    && let (Ok(w), Ok(h)) = (w.parse(), h.parse())
                {
                    o.size = Some((w, h));
                }
            }
            "--menu" if next.is_some() => o.menus.push(take()),
            "--log-input" => {
                o.log_input = true;
                o.log_file = true;
            }
            "--no-incremental-layout" => o.no_incremental_layout = true,
            "--check-layout" => o.check_layout = true,
            // a LaunchAgent's launch (rdil-work's, rdil-alarm's): its value is theirs to read
            // (std::env::args), not a file to open
            "--dil-task" | "--dil-task-data" | "--dil-task-tag" | "--dil-alarm" if next.is_some() => {
                take();
            }
            // what Xcode and LaunchServices add: -NSDocumentRevisionsDebugMode YES, -psn_0_1234
            _ if a.starts_with("-psn_") => {}
            _ if a.starts_with("-N") => {
                i += 1;
            }
            _ if !a.starts_with('-') && !a.is_empty() => o.open_args.push(a.to_string()),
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
        let a = ["--shot", "a.bmp", "--click", "10,20.5", "--wheel", "5,6,-2", "--size", "800x600", "-NSDocumentRevisionsDebugMode", "YES", "--menu", "File/Open", "b.epub"];
        let o = parse_from(a.iter().map(|s| s.to_string()));
        assert_eq!(o.shot, "a.bmp");
        assert_eq!(o.steps, vec![Step::Click(10.0, 20.5), Step::Wheel(5.0, 6.0, -2.0)]);
        assert_eq!(o.size, Some((800, 600)));
        assert_eq!(o.menus, vec!["File/Open".to_string()]);
        assert_eq!(o.open_args, vec!["b.epub".to_string()]);
    }
}
