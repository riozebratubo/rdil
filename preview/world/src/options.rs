//! The preview's command line (dil_preview.cpp's main() and usage()): what to show, on
//! which device, and the scripted run -- gestures, `--set`, `--shot` -- a check plays.

use crate::presets::PRESETS;
use rdil_core::keys;

/// One scripted gesture (DIL's App::Gesture), played one after another.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gesture {
    /// 't' a tap, 's' a swipe, 'h' a hover, 'w' a wheel, 'p' a pinch, 'k' a key, 'z' a
    /// pause (--wait)
    pub kind: char,
    /// device px; a pinch's centre
    pub from: (f32, f32),
    /// a swipe's end; a pinch's spans, start and end
    pub to: (f32, f32),
    /// how long a swipe or a pinch takes, or a wheel's notches, or a pause
    pub ms: f32,
    /// how far a pinch turns
    pub deg: f32,
    pub key: i32,
    pub mods: i32,
    pub text: String,
    pub name: String,
}

#[derive(Clone, Debug)]
pub struct Options {
    pub want: String,
    pub device: String,
    pub os: Option<&'static str>,
    pub landscape: bool,
    pub zoom: f32,
    pub font: String,
    pub font_scale: f32,
    pub dark: bool,
    pub settings: String,
    pub serial: String,
    pub font_pull: bool,
    pub watching: bool,
    pub sets: Vec<String>,
    pub set_delay: f64,
    pub scrolls: Vec<String>,
    pub gestures: Vec<Gesture>,
    pub tap_delay: f64,
    pub dump_inspect: String,
    pub dump_a11y: String,
    pub shot: String,
    pub shot_delay: f64,
    pub shot_window: bool,
    pub shot_each_reload: String,
    pub exit_after_reloads: i32,
    pub frames: i32,
    pub frame_time: f32,
    pub panel: bool,
    pub gl: bool,
    pub warp: bool,
    /// --renderer vulkan (Linux)
    pub vulkan: bool,
    pub log_input: bool,
    pub no_paint_cache: bool,
    pub no_dynamic_paint_cache: bool,
    pub check_paint: bool,
    pub no_incremental_layout: bool,
    pub check_layout: bool,
    /// --layout: a data layout shown in the screen's first Host; --layout-data: the store's
    /// values; --edit-layout: the document the layout editor edits; --edit-do: its commands
    pub layout: String,
    pub layout_data: String,
    pub edit_layout: String,
    pub edit_do: String,
    pub list: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            want: String::new(),
            device: String::new(),
            os: None,
            landscape: false,
            zoom: 0.0,
            font: String::new(),
            font_scale: 1.0,
            dark: false,
            settings: String::new(),
            serial: String::new(),
            font_pull: true,
            watching: true,
            sets: Vec::new(),
            set_delay: 0.0,
            scrolls: Vec::new(),
            gestures: Vec::new(),
            tap_delay: 0.25,
            dump_inspect: String::new(),
            dump_a11y: String::new(),
            shot: String::new(),
            shot_delay: 0.0,
            shot_window: false,
            shot_each_reload: String::new(),
            exit_after_reloads: 0,
            frames: 5,
            frame_time: 0.0,
            panel: true,
            gl: false,
            warp: false,
            vulkan: false,
            log_input: false,
            no_paint_cache: false,
            no_dynamic_paint_cache: false,
            check_paint: false,
            no_incremental_layout: false,
            check_layout: false,
            layout: String::new(),
            layout_data: String::new(),
            edit_layout: String::new(),
            edit_do: String::new(),
            list: false,
        }
    }
}

pub const USAGE: &str = "usage: rdil-preview [<component>|<file.dil>] [options]

  --device <name|index>  device preset (default: the first)
  --os <android|ios>     the system the screen answers as (Dil.platform.os); a device
                         named iPhone or iPad turns it to ios by itself
  --landscape            start rotated
  --zoom <f>             window pixels per device pixel (default: fit)
  --font <file.ttf>      the face to measure and draw with
  --font-scale <f>       the phone's font-size setting, which `sp` follows (default 1)
  --dark                 the phone's dark-mode setting on (Screen.darkMode)
  --settings <file>      where `persist property` is kept between runs; without it
                         nothing persists past the run
  --serial <serial>      the device to pull a missing face from
  --no-font-pull         never run adb, even when a face is missing
  --shot <file.bmp>      save the device's screen and exit
  --shot-window          --shot saves the whole window, panel included
  --shot-each-reload <stem>  after every hot reload, save the device's screen as
                         <stem>.<n>.bmp (scripted reload checks)
  --exit-after-reloads <n>  ...and exit after the n-th one
  --frames <n>           frames to draw before --shot (default: 5)
  --frame-time <t>       every frame takes exactly t (16ms, 0.016s, or ms)
  --shot-delay <s>       ...or wait this many seconds
  --set <prop>=<value>   set a property before drawing; repeatable
  --set-delay <s>        ...after this long instead, once the screen has settled
  --scroll <id>=<dp>     move a ScrollView, as a drag would; repeatable
  --tap <x>,<y>          tap there, in device px, as a finger would; repeatable
  --swipe <x0>,<y0>,<x1>,<y1>[,<ms>]
                         drag from one point to the other in device px, over ms
                         (default 300); repeatable, played in order with --tap
  --pinch <cx>,<cy>,<from>,<to>[,<deg>[,<ms>]]
                         two fingers about cx,cy, from px apart to px apart, turning
                         deg, over ms (default 400)
  --hover <x>,<y>        hover there, as a mouse would, and stay; repeatable
  --wheel <x>,<y>,<n>    n wheel notches there, positive away from the user
  --key <key>            press and release a key: Tab, Shift+Tab, Right, Space, Back,
                         Ctrl+S; repeatable, played in order with the gestures
  --tap-delay <s>        wait before the first gesture (default 0.25)
  --wait <ms>            rest between two gestures
  --dump-inspect <file>  write the properties and every frame that did work
  --dump-a11y <file>     with --shot: the accessibility tree, one line a node, in dp
  --no-watch             do not reload when a .dil is saved
  --no-panel             hide the side panel
  --renderer <name>      Windows: d3d11 (default) or gl. Linux: gl (default) or vulkan
  --warp                 Direct3D 11 on the software rasteriser (WARP)
  --backend <name>       Linux: wayland or x11 (default: Wayland where there is one)
  --log-input            print every mouse button and the pointer event it became
  --no-paint-cache       paint every subtree every frame instead of replaying
  --no-dynamic-paint-cache  replay only the subtrees rdilc proved static
  --check-paint          paint every replayed subtree afresh too and report a mismatch
  --no-incremental-layout  lay out the whole tree on every pass
  --check-layout         after each incremental pass, lay out the whole tree again and
                         report every item the two place differently
  --list                 list the components and presets, then exit
  --layout <file.json>   show a data layout in the screen's Host { }, and show
                         it again whenever it is saved (an app with the dynamic module)
  --layout-data <file>   ...with these keys in the store: an object, each member
                         a key and each array member a list; reloaded on save
  --edit-layout <file>   edit a data layout: the device shows it, the panel edits it
                         (made when missing; --layout-data gives the store's values)
  --edit-do '<cmd>; ...' the editor's commands, one a frame: select <row>, add <Kind>,
                         set <prop>=<value>, id <text>, data <key>=<json>, delete, up,
                         down, in, out, undo, redo, save, sign <key.pem>, interact,
                         click x,y, drag x0,y0,x1,y1, drop <Kind>@x,y (device px)
";

fn floats(v: &str) -> Vec<f32> {
    v.split(',').map(|s| s.trim().parse::<f32>()).take_while(Result::is_ok).map(|r| r.unwrap_or(0.0)).collect()
}

/// `--key`'s value: Ctrl, Shift, Alt or Meta joined by '+' to a key -- a character, or a
/// name from the Key_ list without the prefix. (key, mods, text it types)
pub fn parse_key(v: &str) -> Option<(i32, i32, String)> {
    let mut mods = 0;
    let mut rest = v;
    while let Some(plus) = rest.find('+').filter(|&p| p + 1 < rest.len()) {
        mods |= match rest[..plus].to_ascii_lowercase().as_str() {
            "ctrl" | "control" => keys::ControlModifier,
            "shift" => keys::ShiftModifier,
            "alt" => keys::AltModifier,
            "meta" => keys::MetaModifier,
            _ => return None,
        };
        rest = &rest[plus + 1..];
    }
    let plain = mods & (keys::ControlModifier | keys::AltModifier | keys::MetaModifier) == 0;
    if rest.len() == 1 {
        let ch = rest.as_bytes()[0];
        if ch <= 0x20 || ch >= 0x7F {
            return None;
        }
        let key = ch.to_ascii_uppercase() as i32;
        let text = if plain { (if mods & keys::ShiftModifier != 0 { ch.to_ascii_uppercase() } else { ch.to_ascii_lowercase() } as char).to_string() } else { String::new() };
        return Some((key, mods, text));
    }
    let want = format!("key_{}", rest.to_ascii_lowercase());
    let mut key = keys::NAMED.iter().find(|n| n.name.to_ascii_lowercase() == want)?.code;
    if key == keys::Key_Tab && mods & keys::ShiftModifier != 0 {
        key = keys::Key_Backtab;
    }
    let text = if key == keys::Key_Space && plain { " ".to_string() } else { String::new() };
    Some((key, mods, text))
}

/// 16ms, 0.016s, or a bare number of milliseconds -> seconds.
fn frame_time(v: &str) -> f32 {
    if let Some(ms) = v.strip_suffix("ms") {
        return ms.parse::<f32>().unwrap_or(0.0) / 1000.0;
    }
    if let Some(s) = v.strip_suffix('s') {
        return s.parse::<f32>().unwrap_or(0.0);
    }
    v.parse::<f32>().unwrap_or(0.0) / 1000.0
}

/// The arguments, the program's name left out. Err: what to print before the usage.
pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let mut value = |what: &str| -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("rdil-preview: {what} needs an argument"))
        };
        match a {
            "--os" => {
                let v = value(a)?;
                o.os = Some(if v == "ios" { "ios" } else { "android" });
            }
            "--device" => o.device = value(a)?,
            "--zoom" => o.zoom = value(a)?.parse().unwrap_or(0.0),
            "--font" => o.font = value(a)?,
            "--font-scale" => o.font_scale = value(a)?.parse().unwrap_or(1.0),
            "--dark" => o.dark = true,
            "--settings" => o.settings = value(a)?,
            "--serial" => o.serial = value(a)?,
            "--no-font-pull" => o.font_pull = false,
            "--no-watch" => o.watching = false,
            "--set" => o.sets.push(value(a)?),
            "--set-delay" => o.set_delay = value(a)?.parse().unwrap_or(0.0),
            "--scroll" => o.scrolls.push(value(a)?),
            "--tap" => {
                let v = value(a)?;
                let f = floats(&v);
                if f.len() != 2 {
                    return Err(format!("rdil-preview: --tap wants <x>,<y> in device px, not '{v}'"));
                }
                o.gestures.push(Gesture { kind: 't', from: (f[0], f[1]), ..Gesture::default() });
            }
            "--wait" => o.gestures.push(Gesture { kind: 'z', ms: value(a)?.parse().unwrap_or(0.0), ..Gesture::default() }),
            "--pinch" => {
                let v = value(a)?;
                let f = floats(&v);
                if f.len() < 4 {
                    return Err(format!("rdil-preview: --pinch wants <cx>,<cy>,<from>,<to>[,<deg>[,<ms>]] in device px, not '{v}'"));
                }
                o.gestures.push(Gesture { kind: 'p', from: (f[0], f[1]), to: (f[2], f[3]), deg: f.get(4).copied().unwrap_or(0.0), ms: f.get(5).copied().unwrap_or(400.0), ..Gesture::default() });
            }
            "--hover" | "--wheel" => {
                let turning = a == "--wheel";
                let v = value(a)?;
                let f = floats(&v);
                if f.len() != if turning { 3 } else { 2 } {
                    return Err(format!("rdil-preview: {a} wants {} in device px, not '{v}'", if turning { "<x>,<y>,<notches>" } else { "<x>,<y>" }));
                }
                o.gestures.push(Gesture { kind: if turning { 'w' } else { 'h' }, from: (f[0], f[1]), ms: f.get(2).copied().unwrap_or(0.0), ..Gesture::default() });
            }
            "--key" => {
                let v = value(a)?;
                let Some((key, mods, text)) = parse_key(&v) else {
                    return Err(format!("rdil-preview: --key wants a key, with Ctrl+, Shift+, Alt+ or Meta+ before it when held, as in Tab, Shift+Tab, Right, Space, Back or Ctrl+S; not '{v}'"));
                };
                o.gestures.push(Gesture { kind: 'k', key, mods, text, name: v, ..Gesture::default() });
            }
            "--swipe" => {
                let v = value(a)?;
                let f = floats(&v);
                if f.len() != 4 && f.len() != 5 {
                    return Err(format!("rdil-preview: --swipe wants <x0>,<y0>,<x1>,<y1>[,<ms>] in device px, not '{v}'"));
                }
                o.gestures.push(Gesture { kind: 's', from: (f[0], f[1]), to: (f[2], f[3]), ms: f.get(4).copied().unwrap_or(300.0), ..Gesture::default() });
            }
            "--tap-delay" => o.tap_delay = value(a)?.parse().unwrap_or(0.25),
            "--dump-inspect" => o.dump_inspect = value(a)?,
            "--dump-a11y" => o.dump_a11y = value(a)?,
            "--shot-delay" => o.shot_delay = value(a)?.parse().unwrap_or(0.0),
            "--shot" => o.shot = value(a)?,
            "--shot-window" => o.shot_window = true,
            "--shot-each-reload" => o.shot_each_reload = value(a)?,
            "--exit-after-reloads" => o.exit_after_reloads = value(a)?.parse().unwrap_or(0),
            "--frames" => o.frames = value(a)?.parse().unwrap_or(5),
            "--frame-time" => o.frame_time = frame_time(&value(a)?),
            "--landscape" => o.landscape = true,
            "--no-panel" => o.panel = false,
            "--renderer" => match value(a)?.as_str() {
                v if cfg!(windows) && (v == "gl" || v == "d3d11") => o.gl = v == "gl",
                v if cfg!(target_os = "linux") && (v == "gl" || v == "vulkan") => o.vulkan = v == "vulkan",
                v => return Err(format!("rdil-preview: --renderer is {}, not '{v}'", if cfg!(windows) { "gl or d3d11" } else { "gl or vulkan" })),
            },
            "--warp" => o.warp = true,
            // the shell reads it: the window is its own
            "--backend" if cfg!(target_os = "linux") => {
                value(a)?;
            }
            "--log-input" => o.log_input = true,
            "--no-paint-cache" => o.no_paint_cache = true,
            "--no-dynamic-paint-cache" => o.no_dynamic_paint_cache = true,
            "--check-paint" => o.check_paint = true,
            "--no-incremental-layout" => o.no_incremental_layout = true,
            "--check-layout" => o.check_layout = true,
            "--layout" => o.layout = value(a)?,
            "--layout-data" => o.layout_data = value(a)?,
            "--edit-layout" => o.edit_layout = value(a)?,
            "--edit-do" => o.edit_do = value(a)?,
            "--list" => o.list = true,
            "-h" | "--help" => return Err(String::new()),
            _ if a.starts_with('-') => return Err(format!("rdil-preview: unknown option {a}")),
            _ if o.want.is_empty() => o.want = a.to_string(),
            _ => return Err("rdil-preview: one component at a time".to_string()),
        }
        i += 1;
    }
    // a device that is an iPhone or an iPad answers as iOS unless --os said otherwise
    if o.os.is_none()
        && let Some(i) = crate::presets::find(&o.device)
        && (PRESETS[i].name.starts_with("iPhone") || PRESETS[i].name.starts_with("iPad"))
    {
        o.os = Some("ios");
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn gestures_in_order() {
        let o = parse(&args("Main --tap 10,20 --swipe 1,2,3,4 --key Shift+Tab --wait 100 --wheel 5,6,-2")).unwrap();
        assert_eq!(o.want, "Main");
        let kinds: String = o.gestures.iter().map(|g| g.kind).collect();
        assert_eq!(kinds, "tskzw");
        assert_eq!(o.gestures[1].ms, 300.0);
        assert_eq!(o.gestures[2].key, keys::Key_Backtab);
        assert_eq!(o.gestures[4].ms, -2.0);
    }

    #[test]
    fn keys_and_times() {
        assert_eq!(parse_key("a"), Some(('A' as i32, 0, "a".to_string())));
        assert_eq!(parse_key("Shift+a"), Some(('A' as i32, keys::ShiftModifier, "A".to_string())));
        assert_eq!(parse_key("Ctrl+S").map(|k| k.2), Some(String::new()));
        assert_eq!(parse_key("Space").map(|k| k.2), Some(" ".to_string()));
        assert_eq!(parse_key("Bogus+X"), None);
        assert_eq!(frame_time("16ms"), 0.016);
        assert_eq!(frame_time("0.5s"), 0.5);
        assert_eq!(frame_time("20"), 0.02);
        assert!(parse(&args("--tap 1")).is_err());
        assert_eq!(parse(&args("--device iPhone-nope")).unwrap().os, None);
        assert_eq!(parse(&args("--device 4")).unwrap().os, Some("ios"));
    }
}
