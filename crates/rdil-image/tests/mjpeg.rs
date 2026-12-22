//! A Motion JPEG frame -- a webcam's, with no Huffman tables of its own -- decodes with
//! the standard's (D92 stage 4, the Linux camera; DIL's dil_jpeg.cpp standard_tables).

use rdil_image::encode::encode_jpeg;
use rdil_image::jpeg::decode_jpeg;

/// The file without its DHT segments.
fn without_tables(jpeg: &[u8]) -> Vec<u8> {
    let mut out = jpeg[..2].to_vec();
    let mut p = 2;
    while p + 4 <= jpeg.len() {
        let (marker, len) = (jpeg[p + 1], usize::from(u16::from_be_bytes([jpeg[p + 2], jpeg[p + 3]])));
        if marker == 0xDA {
            out.extend_from_slice(&jpeg[p..]); // the scan and what follows
            break;
        }
        if marker != 0xC4 {
            out.extend_from_slice(&jpeg[p..p + 2 + len]);
        }
        p += 2 + len;
    }
    out
}

#[test]
fn a_frame_with_no_tables_decodes_with_the_standard_ones() {
    let (w, h) = (48, 32);
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 5) as u8, (i / w * 7) as u8, ((i * 3) % 256) as u8, 255]).collect();
    let jpeg = encode_jpeg(&rgba, w, h, 85);
    let bare = without_tables(&jpeg);
    assert!(bare.len() < jpeg.len() && !bare.windows(2).any(|m| m == [0xFF, 0xC4]), "the tables are gone");
    let a = decode_jpeg(&jpeg, 0, 0).expect("with tables");
    let b = decode_jpeg(&bare, 0, 0).expect("without tables");
    assert_eq!((b.width, b.height), (w, h));
    assert_eq!(a.rgba, b.rgba);
}
