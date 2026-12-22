// rdil-pdfium on the phone (R14c; DIL's PDFIUM): libpdfium.so packed beside libmain.so
// from rdil_shared_libs/, loaded with it, and the desktop suite's PDF read back -- the
// page, its text, a picture, the outline, and a render.
//
//   .\tests\rdil-test-device.ps1 -Serial <s> -TestArgs PdfPhone

use rdil_pdfium::{Document, OpenError, ffi};
use rdil_test::*;

include!("../../crates/rdil-pdfium/tests/common/sample.rs");

fn dir() -> String {
    rdil_sys::android::glue::activity().map(|a| a.internal.clone()).unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned())
}

rdil_test!(PdfPhone, a_pdf_read_back, {
    let path = format!("{}/rdil-pdfium-sample.pdf", dir());
    verify!(std::fs::write(&path, sample()).is_ok());
    let doc = Document::open(&path, None);
    verify!(doc.is_ok());
    let Ok(doc) = doc else { return };
    compare!(doc.page_count(), 1);
    compare!(doc.page_size(0), Some((200.0, 100.0)));
    let page = doc.page(0);
    verify!(page.is_some());
    let Some(page) = page else { return };
    let all = page.text().map(|t| t.all());
    compare!(all, Some("Hello rdil".to_string()));
    let images = page.images();
    compare!(images.len(), 1);
    let bgra = page.render_bgra(200, 100, ffi::FPDF_ANNOT);
    compare!(bgra.len(), 200 * 100 * 4);
    let at = |x: usize, y: usize| bgra[(y * 200 + x) * 4..(y * 200 + x) * 4 + 4].to_vec();
    compare!(at(2, 2), vec![255u8, 255, 255, 255]);
    compare!(at(165, 15), vec![0u8, 0, 255, 255]);
    drop(page);
    let outline = doc.outline();
    compare!(outline.len(), 1);
    compare!(outline[0].title.clone(), "Chapter One".to_string());
    let _ = std::fs::remove_file(&path);
});

rdil_test!(PdfPhone, what_does_not_open, {
    compare!(Document::open(&format!("{}/none-such.pdf", dir()), None).err(), Some(OpenError::File));
});
