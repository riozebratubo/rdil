//! rdil-pdfium over a PDF written here: one 200 x 100 pt page with "Hello rdil" in
//! Helvetica, a 2 x 2 picture, and a two-level outline -- opened, measured, rendered, its
//! text, picture and outline read back. And the errors: a missing file, a non-PDF.
//!
//!   cargo test -p rdil-pdfium

use rdil_pdfium::{Document, OpenError, ffi};

include!("common/sample.rs");

fn write(name: &str, bytes: &[u8]) -> String {
    let dir = std::env::temp_dir().join("rdil-pdfium-test");
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join(name);
    std::fs::write(&p, bytes).expect("temp file");
    p.to_string_lossy().into_owned()
}

#[test]
fn a_pdf_read_back() {
    let path = write("sample.pdf", &sample());
    let doc = Document::open(&path, None).expect("opens");
    assert_eq!(doc.page_count(), 1);
    assert_eq!(doc.page_size(0), Some((200.0, 100.0)));
    assert_eq!(doc.page_size(1), None);
    assert!(doc.page(1).is_none());

    let page = doc.page(0).expect("page 0");
    assert_eq!(page.size(), (200.0, 100.0));

    let text = page.text().expect("text");
    assert_eq!(text.all(), "Hello rdil");
    assert_eq!(text.count(), 10);
    let (l, r, b, t) = text.char_box(0).expect("a box");
    assert!(l >= 19.0 && r > l && t > b && b >= 35.0, "H at 20,40: {l} {r} {b} {t}");
    assert!((text.font_size(0) - 24.0).abs() < 0.01);
    let (font, _) = text.font_info(0).expect("a font");
    assert!(font.contains("Helvetica"), "{font}");

    let images = page.images();
    assert_eq!(images.len(), 1);
    let im = images[0];
    assert_eq!((im.width, im.height), (2, 2));
    assert!((im.left - 160.0).abs() < 0.01 && (im.right - 180.0).abs() < 0.01 && (im.bottom - 70.0).abs() < 0.01);
    let (w, h, px) = page.image_bgra(im.index).expect("its pixels");
    // drawn at its matrix: 20 x 20 pt, one pixel a point
    assert_eq!((w, h), (20, 20));
    // the top-left pixel is red: BGRA
    assert_eq!(&px[0..4], &[0, 0, 255, 255]);

    // drawn: black text on white, and the picture's red corner at (160..170, 10..20)
    let bgra = page.render_bgra(200, 100, ffi::FPDF_ANNOT);
    assert_eq!(bgra.len(), 200 * 100 * 4);
    let at = |x: usize, y: usize| &bgra[(y * 200 + x) * 4..(y * 200 + x) * 4 + 4];
    assert_eq!(at(2, 2), &[255, 255, 255, 255]);
    assert_eq!(at(165, 15), &[0, 0, 255, 255]);
    let dark = (0..200 * 100).filter(|i| bgra[i * 4] < 100 && bgra[i * 4 + 1] < 100 && bgra[i * 4 + 2] < 100).count();
    assert!(dark > 100, "the text is drawn: {dark} dark pixels");

    drop(text);
    drop(page);
    let outline = doc.outline();
    assert_eq!(outline.len(), 1);
    assert_eq!(outline[0].title, "Chapter One");
    assert_eq!(outline[0].page, 0);
    assert_eq!(outline[0].children.len(), 1);
    assert_eq!(outline[0].children[0].title, "Section A");
}

#[test]
fn what_does_not_open() {
    let missing = std::env::temp_dir().join("rdil-pdfium-test/none-such.pdf");
    assert_eq!(Document::open(&missing.to_string_lossy(), None).err(), Some(OpenError::File));
    let path = write("not.pdf", b"this is not a PDF at all");
    assert_eq!(Document::open(&path, None).err(), Some(OpenError::Format));
}
