//! The system clipboard (DIL's dil_clipboard_linux.cpp), through whichever display is
//! open: text, pictures (as PNG), files (text/uri-list, and GNOME's own list), HTML and
//! any MIME type.

use crate::display::Display;
use rdil_ui::screen::{ClipImage, ClipboardHost};
use std::cell::RefCell;
use std::rc::Rc;

/// The display, shared between the host's loop and what the runtime calls inside a frame.
pub type Shared = Rc<RefCell<Box<dyn Display>>>;

thread_local! {
    static DISPLAY: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

pub(crate) fn set_display(d: Option<Shared>) {
    DISPLAY.with(|x| *x.borrow_mut() = d);
}

fn with<R: Default>(f: impl FnOnce(&mut dyn Display) -> R) -> R {
    DISPLAY.with(|d| d.borrow().as_ref().and_then(|d| d.try_borrow_mut().ok().map(|mut d| f(d.as_mut())))).unwrap_or_default()
}

/// A token for a program about to be started (Display::launch_token). The frame thread's.
pub fn launch_token() -> String {
    with(|d| d.launch_token())
}

const TEXT: &str = "text/plain;charset=utf-8";
const URIS: &str = "text/uri-list";

/// An Automatic drag of ours, handed to the display (the tree's drag-out host).
pub(crate) fn drag_out(_tree: &mut rdil_ui::item::Tree, out: &rdil_ui::drop::DragOut) -> bool {
    let (data, allow_move) = drag_data(out);
    !data.is_empty() && with(|d| d.drag_out(data, allow_move))
}

/// What a drag of ours offers, by type, and whether it may be taken as a move.
pub fn drag_data(out: &rdil_ui::drop::DragOut) -> (Vec<(String, Vec<u8>)>, bool) {
    let mut data: Vec<(String, Vec<u8>)> = Vec::new();
    for (mime, body) in &out.data {
        if mime == "text/plain" {
            data.push((TEXT.to_string(), body.as_bytes().to_vec()));
        }
        data.push((mime.clone(), body.as_bytes().to_vec()));
    }
    if !out.urls.is_empty() {
        // RFC 2483's line ends
        let list: String = out.urls.iter().map(|u| format!("{u}\r\n")).collect();
        data.push((URIS.to_string(), list.into_bytes()));
    }
    // MoveAction
    let allow_move = out.supported & 2 != 0;
    (data, allow_move)
}

pub(crate) fn uri_of(path: &str) -> String {
    let mut out = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The local paths of a text/uri-list.
pub fn paths_of(list: &str) -> Vec<String> {
    list.lines().map(str::trim).filter(|l| l.starts_with("file://")).map(crate::options::path_of).collect()
}

/// What a clipboard offers and takes: a window system's, by type.
pub trait Board {
    fn types(&mut self) -> Vec<String>;
    fn read(&mut self, mime: &str) -> Option<Vec<u8>>;
    fn put(&mut self, items: Vec<(String, Vec<u8>)>);
}

/// The host's own: whichever display is open.
struct DisplayBoard;

impl Board for DisplayBoard {
    fn types(&mut self) -> Vec<String> {
        with(|d| d.clipboard_types())
    }
    fn read(&mut self, mime: &str) -> Option<Vec<u8>> {
        with(|d| d.clipboard_read(mime))
    }
    fn put(&mut self, items: Vec<(String, Vec<u8>)>) {
        with(|d| d.clipboard_put(items));
    }
}

/// The desktop's clipboard with its types as they are, for native code that puts or reads more
/// than one at once (a file manager's list of files with its mark of a cut). The frame
/// thread's.
pub fn board() -> impl Board {
    DisplayBoard
}

/// The runtime's clipboard over a [`Board`]: which type is text, a picture, files, HTML.
pub struct Clipboard(Box<dyn Board>);

impl Clipboard {
    /// Over the display the host has open.
    pub(crate) fn host() -> Clipboard {
        Clipboard(Box::new(DisplayBoard))
    }

    /// Over another's calls (the preview's reload library, whose window is its shell's).
    pub fn over(board: Box<dyn Board>) -> Clipboard {
        Clipboard(board)
    }
}

impl ClipboardHost for Clipboard {
    fn read_text(&mut self) -> Option<String> {
        Some(self.0.read(TEXT).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default())
    }

    fn write_text(&mut self, text: &str) {
        self.0.put(vec![(TEXT.to_string(), text.as_bytes().to_vec()), ("text/plain".to_string(), text.as_bytes().to_vec())]);
    }

    fn has_text(&mut self) -> Option<bool> {
        Some(self.0.types().iter().any(|t| t.starts_with("text/plain") || t == "UTF8_STRING" || t == "STRING"))
    }

    fn has_image(&mut self) -> bool {
        self.0.types().iter().any(|t| t == "image/png" || t == "image/bmp" || t == "image/jpeg")
    }

    fn read_image(&mut self) -> Option<ClipImage> {
        let types = self.0.types();
        let mime = ["image/png", "image/bmp", "image/jpeg"].into_iter().find(|m| types.iter().any(|t| t == m))?;
        let bytes = self.0.read(mime)?;
        Some(ClipImage::Encoded(bytes))
    }

    fn write_image(&mut self, path: &str, file: &[u8], rgba: &[u8], width: i32, height: i32) -> bool {
        // as PNG, and as the file it came from when that is another type
        let png = rdil_image::encode::encode_png(rgba, width, height, 1);
        let mut items = vec![("image/png".to_string(), png)];
        if !file.is_empty() && !path.to_ascii_lowercase().ends_with(".png") {
            let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            let mime = match ext.as_str() {
                "jpg" | "jpeg" => "image/jpeg",
                "bmp" => "image/bmp",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "svg" => "image/svg+xml",
                _ => "",
            };
            if !mime.is_empty() {
                items.push((mime.to_string(), file.to_vec()));
            }
        }
        self.0.put(items);
        true
    }

    fn read_files(&mut self) -> Vec<String> {
        self.0.read(URIS).map_or_else(Vec::new, |b| paths_of(&String::from_utf8_lossy(&b)))
    }

    fn read_html(&mut self) -> String {
        self.0.read("text/html").map_or_else(String::new, |b| String::from_utf8_lossy(&b).into_owned())
    }

    fn formats(&mut self) -> Vec<String> {
        self.0.types()
    }

    fn read_data(&mut self, mime: &str) -> Vec<u8> {
        self.0.read(mime).unwrap_or_default()
    }

    fn write_files(&mut self, paths: &[String]) -> bool {
        let list: Vec<String> = paths.iter().map(|p| uri_of(p)).collect();
        let uris = format!("{}\r\n", list.join("\r\n"));
        let gnome = format!("copy\n{}", list.join("\n"));
        let text = paths.join("\n");
        self.0.put(vec![(URIS.to_string(), uris.into_bytes()), ("x-special/gnome-copied-files".to_string(), gnome.into_bytes()), (TEXT.to_string(), text.into_bytes())]);
        true
    }

    fn write_html(&mut self, html: &str, plain: &str) -> bool {
        self.0.put(vec![("text/html".to_string(), html.as_bytes().to_vec()), (TEXT.to_string(), plain.as_bytes().to_vec())]);
        true
    }

    fn write_data(&mut self, mime: &str, bytes: &[u8]) -> bool {
        self.0.put(vec![(mime.to_string(), bytes.to_vec())]);
        true
    }
}
