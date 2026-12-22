// The PDF the rdil-pdfium suites read: one 200 x 100 pt page with "Hello rdil" in
// Helvetica at (20, 40), a 2 x 2 picture (red, green / blue, white) placed 20 x 20 at
// (160, 70), and a two-level outline. Included by tests/pdf.rs and by
// tests/android-device/pdf_device.rs.

/// A PDF of `objects` (each "N 0 obj ... endobj" body, numbered from 1), with its xref.
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

fn sample() -> Vec<u8> {
    let content = b"BT /F1 24 Tf 20 40 Td (Hello rdil) Tj ET q 20 0 0 20 160 70 cm /Im1 Do Q".to_vec();
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend_from_slice(&content);
    stream.extend_from_slice(b"\nendstream");
    // red, green / blue, white
    let pixels: [u8; 12] = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let mut image = b"<< /Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceRGB /BitsPerComponent 8 /Length 12 >>\nstream\n".to_vec();
    image.extend_from_slice(&pixels);
    image.extend_from_slice(b"\nendstream");
    pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 7 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 6 0 R >> >> >>".to_vec(),
        stream,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        image,
        b"<< /Type /Outlines /First 8 0 R /Last 8 0 R /Count 2 >>".to_vec(),
        b"<< /Title (Chapter One) /Parent 7 0 R /Dest [3 0 R /Fit] /First 9 0 R /Last 9 0 R /Count 1 >>".to_vec(),
        b"<< /Title (Section A) /Parent 8 0 R /Dest [3 0 R /Fit] >>".to_vec(),
    ])
}
