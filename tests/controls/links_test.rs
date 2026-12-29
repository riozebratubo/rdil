//! Links: the parts that come before the inbound module (DIL's
//! tests/controls-links/links_dtest.cpp, against screens/links_element.dil, its Inbound
//! taken out): a DropArea inside something hidden takes no drop; another app's drag lands
//! on an area without keys; the clipboard carries a picture and files (over a fake host:
//! the test never touches the real clipboard).
//!
//! The link and share cases (Inbound, R14h: rdil-ui's inbound, delivered as the hosts
//! deliver them). Left for later: an in-app drag staying in its window (DIL fakes two
//! Window elements with its window-of hook: with the multi-window hosts); the Windows drop
//! target (the Windows host, R9).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify, verify2};
use rdil_test_controls::style::links_element::LinksElement;
use rdil_ui::generated::NoUp;
use rdil_ui::screen::{ClipImage, ClipboardHost};
use rdil_ui::Vec2;
use std::cell::RefCell;
use std::rc::Rc;

type S = Screen<LinksElement>;

fn screen() -> S {
    Screen::with(ScreenOptions::default())
}

// A DropArea inside something hidden takes no drop: it keeps its own `visible` and the
// frame it last had, so only what holds it can say it is not shown.
use rdil_ui::inbound as platform;

/// A LINKS build's schemes (DIL's generated install_links), the state as at start.
fn install_links() {
    platform::reset();
    platform::set_link_schemes(&["dillinks", "Other+Scheme"]);
}

rdil_test!(Links, schemes_tell_links_from_files, {
    install_links();
    verify!(platform::is_link("dillinks://item/42"));
    verify!(platform::is_link("DILLINKS:item"));
    verify!(platform::is_link("other+scheme:x"));
    verify!(!platform::is_link("C:\\Users\\a.txt"));
    verify!(!platform::is_link("https://example.com/links"));
    verify!(!platform::is_link("notes.txt"));
    verify!(!platform::is_link(""));
});

rdil_test!(Links, the_launch_link_waits_for_the_screen, {
    install_links();
    // what a host does before the first screen: nobody is listening yet
    platform::deliver_link("dillinks://start", true);
    compare!(platform::launch_url(), "dillinks://start");
    let mut s = screen();
    s.frames(2);
    compare!(s.link_hits(), 1);
    compare!(s.links(), "dillinks://start;");
    compare!(s.text("#launch"), "dillinks://start");
    // one arriving while it runs
    platform::deliver_link("dillinks://item/42", false);
    s.frames(1);
    compare!(s.link_hits(), 2);
    compare!(s.text("#last"), "dillinks://item/42 2 0");
    // a later link is not the launch one
    compare!(platform::launch_url(), "dillinks://start");
});

rdil_test!(Links, a_share_arrives_with_its_files, {
    install_links();
    let mut s = screen();
    s.frames(2);
    platform::deliver_shared(platform::Shared {
        text: "look at this".into(),
        subject: "subj".into(),
        files: vec!["/cache/dil_shared/1/a.jpg".into(), "/cache/dil_shared/1/b.pdf".into()],
        mime_types: vec!["image/jpeg".into(), "application/pdf".into()],
    });
    s.frames(1);
    compare!(s.share_hits(), 1);
    compare!(s.share_text(), "look at this");
    compare!(s.share_files(), "/cache/dil_shared/1/a.jpg|/cache/dil_shared/1/b.pdf");
    compare!(s.share_types(), "image/jpeg|application/pdf");
    // lastFiles, a list property of a native object, polled whole
    let last = s.text("#last");
    verify2!(last.contains(" 2"), last);
});

rdil_test!(Links, a_screen_gone_hears_nothing, {
    install_links();
    {
        let mut s = screen();
        s.frames(2);
    }
    // the listener the destroyed element left must not be called: both wait for the next
    platform::deliver_link("dillinks://after", false);
    platform::deliver_shared(platform::Shared { text: "late".into(), ..Default::default() });
    let mut s2 = screen();
    s2.frames(2);
    compare!(s2.link_hits(), 1);
    compare!(s2.links(), "dillinks://after;");
    compare!(s2.share_text(), "late");
});

// A listener another one removed while a link or a share was being handed out is not
// called with it (DIL review 2026-11-05e).
rdil_test!(Links, a_listener_removed_by_another_hears_nothing_more, {
    install_links();
    let counts = Rc::new(RefCell::new((0, 0)));
    let second: Rc<RefCell<(i32, i32)>> = Rc::default();
    let s2 = second.clone();
    let first_link = platform::add_link_listener(move |_| platform::remove_link_listener(s2.borrow().0));
    let c = counts.clone();
    second.borrow_mut().0 = platform::add_link_listener(move |_| c.borrow_mut().0 += 1);
    let s2 = second.clone();
    let first_share = platform::add_share_listener(move |_| platform::remove_share_listener(s2.borrow().1));
    let c = counts.clone();
    second.borrow_mut().1 = platform::add_share_listener(move |_| c.borrow_mut().1 += 1);
    platform::deliver_link("dillinks://removed", false);
    platform::deliver_shared(platform::Shared { text: "removed".into(), ..Default::default() });
    compare!(*counts.borrow(), (0, 0));
    platform::remove_link_listener(first_link);
    platform::remove_share_listener(first_share);
});

rdil_test!(Links, a_hidden_drop_area_takes_no_drop, {
    let mut s = screen();
    s.between(|k, cx, c| k.set_hidden_shown(cx, c, true));
    s.frames(2);
    s.between(|k, cx, c| k.set_hidden_shown(cx, c, false));
    s.frames(2);
    s.between(|k, cx, c| k.set_chip_dragging(cx, c, true));
    s.frames(2);
    s.call_with(|k, cx, c| k.fn_drop_chip(cx, c, &mut NoUp));
    s.frames(2);
    compare!(s.hidden_hits(), 0);
    compare!(s.keyed_hits(), 1);
});

rdil_test!(Links, another_apps_drag_lands_on_an_area_without_keys, {
    let mut s = screen();
    s.frames(2);
    let k = s.options().scale;
    let (over_any, over_keyed, over_none) = (Vec2::new(200.0 * k, 200.0 * k), Vec2::new(200.0 * k, 450.0 * k), Vec2::new(200.0 * k, 50.0 * k));

    s.cx().tree.external_drag_enter(over_none);
    s.frames(1);
    verify!(s.cx().tree.external_drag_active());
    verify!(!s.any_over());
    verify!(!s.cx().tree.external_drag_over(over_none));
    verify!(!s.cx().tree.external_drag_over(over_keyed)); // it asks for keys: not another app's
    verify!(s.cx().tree.external_drag_over(over_any));

    s.cx().tree.external_drag_move(over_any);
    s.frames(1);
    verify!(s.any_over());
    verify!(!s.keyed_over());

    s.cx().tree.external_drag_move(over_keyed);
    s.frames(1);
    verify!(!s.any_over());
    verify!(!s.keyed_over());

    s.cx().tree.external_drag_move(over_any);
    s.frames(1);
    verify!(s.cx().tree.external_drag_drop(over_any, &["C:\\a.txt".to_string(), "C:\\b c.png".to_string()], ""));
    s.frames(1);
    compare!(s.drop_hits(), 1);
    compare!(s.drop_files(), "C:\\a.txt|C:\\b c.png");
    compare!(s.drop_text(), "");
    verify!(!s.any_over());
    verify!(!s.cx().tree.external_drag_active());

    // Text, then a drop where nothing takes it, then one that leaves.
    s.cx().tree.external_drag_enter(over_any);
    s.frames(1);
    verify!(s.cx().tree.external_drag_drop(over_any, &[], "hello"));
    s.frames(1);
    compare!(s.drop_hits(), 2);
    compare!(s.drop_text(), "hello");

    s.cx().tree.external_drag_enter(over_keyed);
    verify!(!s.cx().tree.external_drag_drop(over_keyed, &["x".to_string()], ""));
    s.frames(1);
    compare!(s.keyed_hits(), 0);
    compare!(s.drop_hits(), 2);

    s.cx().tree.external_drag_enter(over_any);
    s.frames(1);
    verify!(s.any_over());
    s.cx().tree.external_drag_leave();
    s.frames(1);
    verify!(!s.any_over());
    compare!(s.drop_hits(), 2);
});

rdil_test!(Links, an_area_says_what_it_would_do_with_no_key_held, {
    use rdil_ui::keys;
    use rdil_ui::drop::{COPY_ACTION, MOVE_ACTION};
    let mut s = screen();
    s.frames(2);
    let k = s.options().scale;
    let at = Vec2::new(200.0 * k, 200.0 * k);
    let both = COPY_ACTION | MOVE_ACTION;
    let files = ["/home/me/a.txt".to_string()];

    // no preference: a copy
    s.cx().tree.external_drag_actions(both, 0);
    s.cx().tree.external_drag_enter(at);
    s.frames(1);
    verify!(s.cx().tree.external_drag_over(at));
    compare!(s.cx().tree.external_drag_action(), COPY_ACTION);

    // a move preferred, while the drag is over it: heard at the next tick
    s.between(|k, cx, c| k.set_prefers(cx, c, MOVE_ACTION));
    s.frames(2);
    verify!(s.cx().tree.external_drag_over(at));
    compare!(s.cx().tree.external_drag_action(), MOVE_ACTION);

    // the keys still say otherwise, and are the app's word on what is held meanwhile
    s.cx().tree.external_drag_actions(both, keys::ControlModifier);
    s.frames(1);
    verify!(s.cx().tree.external_drag_over(at));
    compare!(s.cx().tree.external_drag_action(), COPY_ACTION);
    compare!(s.cx().tree.held_modifiers_app(), keys::ControlModifier);

    // let go with no key: landed as a move
    s.cx().tree.external_drag_actions(both, 0);
    s.frames(1);
    s.cx().tree.external_drag_carries(files.to_vec());
    compare!(s.cx().tree.external_drag_files(), files.to_vec());
    verify!(s.cx().tree.external_drag_drop(at, &files, ""));
    s.frames(1);
    compare!(s.dropped_as(), MOVE_ACTION);
    verify!(s.cx().tree.external_drag_files().is_empty());

    // a drag that leaves takes its keys and its files with it
    s.cx().tree.external_drag_actions(both, keys::ShiftModifier);
    s.cx().tree.external_drag_enter(at);
    s.cx().tree.external_drag_leave();
    compare!(s.cx().tree.held_modifiers_app(), 0);
});

// ---- the clipboard beyond text (C5), over a fake platform half ----

#[derive(Default)]
struct FakeClip {
    /// as a platform that keeps PNG holds it
    png: Vec<u8>,
    /// ...or one that keeps only pixels
    rgba: Vec<u8>,
    w: i32,
    h: i32,
    files: Vec<String>,
    reads: i32,
    text: String,
}

struct Fake(Rc<RefCell<FakeClip>>);

impl ClipboardHost for Fake {
    fn read_text(&mut self) -> Option<String> {
        Some(self.0.borrow().text.clone())
    }
    fn write_text(&mut self, text: &str) {
        self.0.borrow_mut().text = text.to_string();
    }
    fn has_image(&mut self) -> bool {
        let c = self.0.borrow();
        !c.png.is_empty() || !c.rgba.is_empty()
    }
    fn read_image(&mut self) -> Option<ClipImage> {
        let mut c = self.0.borrow_mut();
        c.reads += 1;
        if !c.png.is_empty() {
            return Some(ClipImage::Encoded(c.png.clone()));
        }
        if c.rgba.is_empty() {
            return None;
        }
        Some(ClipImage::Rgba { pixels: c.rgba.clone(), width: c.w, height: c.h })
    }
    fn write_image(&mut self, _path: &str, file: &[u8], rgba: &[u8], width: i32, height: i32) -> bool {
        let mut c = self.0.borrow_mut();
        (c.png, c.rgba, c.w, c.h) = (file.to_vec(), rgba.to_vec(), width, height);
        true
    }
    fn read_files(&mut self) -> Vec<String> {
        self.0.borrow().files.clone()
    }
    fn write_files(&mut self, paths: &[String]) -> bool {
        self.0.borrow_mut().files = paths.to_vec();
        true
    }
}

fn slurp(p: &str) -> Vec<u8> {
    std::fs::read(p).unwrap_or_default()
}

rdil_test!(Links, the_clipboard_carries_a_picture_and_files, {
    let clip = Rc::new(RefCell::new(FakeClip::default()));
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/rdil-links/clip").replace('\\', "/");
    let _ = std::fs::create_dir_all(&dir);

    // A 3x2 picture with alpha, as a PNG file.
    let px: [u8; 24] = [255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 10, 20, 30, 128, 200, 200, 200, 0, 1, 2, 3, 4];
    let src = format!("{dir}/src.png");
    verify!(rdil_image::encode::write_image_file(&src, &px, 3, 2, 90));

    let fake = clip.clone();
    let mut s: S = Screen::with_setup(ScreenOptions::default(), move |cx| rdil_ui::screen::clipboard::set_host(cx, Box::new(Fake(fake))));
    s.frames(2);
    verify!(!s.has_pic());
    compare!(s.pic(), "");
    compare!(s.file_count(), 0);

    let call = |s: &mut S, f: &dyn Fn(&mut LinksElement, &mut rdil_ui::Cx, &rdil_ui::Ctx) -> bool| {
        let mut out = false;
        s.call_with(|k, cx, c| out = f(k, cx, c));
        out
    };
    let path = |p: &str| p.to_string();

    verify!(call(&mut s, &|k, cx, c| k.fn_copy_image(cx, c, &mut NoUp, path(&src))));
    s.frames(2);
    verify!(s.has_pic());
    verify2!(s.pic().starts_with("image://clipboard/"), s.pic().to_string());
    // The Image showing it decoded the clipboard's picture.
    verify2!(clip.borrow().reads > 0, "image://clipboard was never read");

    // Saved as the platform had it (PNG to .png), and through pixels to .jpg.
    let out_png = format!("{dir}/out.png");
    verify!(call(&mut s, &|k, cx, c| k.fn_save_pic(cx, c, &mut NoUp, path(&out_png))));
    verify!(slurp(&out_png) == slurp(&src));
    let out_jpg = format!("{dir}/out.jpg");
    verify!(call(&mut s, &|k, cx, c| k.fn_save_pic(cx, c, &mut NoUp, path(&out_jpg))));
    let jpg = slurp(&out_jpg);
    verify!(jpg.len() > 4 && jpg[0] == 0xFF && jpg[1] == 0xD8);

    // A platform with only pixels (a Windows DIB): saved as PNG, the same pixels.
    clip.borrow_mut().png.clear();
    let from_dib = format!("{dir}/fromdib.png");
    verify!(call(&mut s, &|k, cx, c| k.fn_save_pic(cx, c, &mut NoUp, path(&from_dib))));
    let back = rdil_image::png::decode_png(&slurp(&from_dib));
    verify!(back.is_ok());
    if let Ok(b) = back {
        compare!(b.width, 3);
        compare!(b.height, 2);
        verify!(b.rgba == px);
    }
    let out_bmp = format!("{dir}/out.bmp");
    verify!(!call(&mut s, &|k, cx, c| k.fn_save_pic(cx, c, &mut NoUp, path(&out_bmp)))); // neither .png nor .jpg

    // A new picture is a new name: the Image does not keep the old one.
    let first = s.pic().to_string();
    verify!(call(&mut s, &|k, cx, c| k.fn_copy_image(cx, c, &mut NoUp, path(&src))));
    s.frames(1);
    verify!(s.pic() != first);
    let missing = format!("{dir}/missing.png");
    verify!(!call(&mut s, &|k, cx, c| k.fn_copy_image(cx, c, &mut NoUp, path(&missing))));

    // Files.
    verify!(call(&mut s, &|k, cx, c| k.fn_copy_files(cx, c, &mut NoUp, "C:\\a.txt".into(), "C:\\b.txt".into())));
    s.frames(1);
    compare!(s.file_count(), 2);
    compare!(s.first_file(), "C:\\a.txt");
});

rdil_test_main!();
