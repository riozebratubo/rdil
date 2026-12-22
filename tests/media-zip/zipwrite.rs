//! DIL's tests/media-zip/zipwrite-test.cpp: rdil-zip's Writer round trips, read back by its
//! Archive, then by Python's zipfile (second-opinion.py, when python is on the PATH):
//!   - members of every kind: text that deflates, noise that Auto stores, an empty member, a
//!     forced Store and a forced Deflate, a UTF-8 name, a directory, a file added from disk,
//!     and a backslash name made a slash;
//!   - every member's bytes, size, method and CRC-32 as written;
//!   - the same archive with ZIP64 records forced on everything;
//!   - 70000 members, past the classic 65535, which needs the ZIP64 end;
//!   - exactly 65535 members under a classic end record (no ZIP64 locator);
//!   - files past 16 MB streamed;
//!   - errors: add before open, an empty name, a file that is not there.
//!
//!   .\tests\rdil-test.ps1 -Suites rdil-test-media-zip/zipwrite

use rdil_test::*;
use rdil_zip::{crc32, Archive, Method, Writer};

type Bytes = Vec<u8>;

fn work() -> std::path::PathBuf {
    let d = std::env::temp_dir().join("rdil-zipwrite-test");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn at(name: &str) -> String {
    work().join(name).to_string_lossy().into_owned()
}

fn text_bytes(n: usize) -> Bytes {
    let words = ["roast ", "profile ", "crack ", "yellowing ", "cool\n"];
    let mut b = Vec::with_capacity(n);
    let mut i = 0;
    while b.len() < n {
        for c in words[i % 5].bytes() {
            if b.len() < n {
                b.push(c);
            }
        }
        i += 1;
    }
    b
}

fn noise(n: usize, seed: u32) -> Bytes {
    let mut r = seed;
    (0..n)
        .map(|_| {
            r = r.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (r >> 16) as u8
        })
        .collect()
}

struct Want {
    name: String,
    data: Bytes,
    /// what it must be stored with, -1: either
    method: i32,
}

fn wants() -> Vec<Want> {
    let w = |n: &str, d: Bytes, m: i32| Want { name: n.into(), data: d, method: m };
    vec![
        w("rows.db", text_bytes(200_000), 8),
        w("noise.bin", noise(50_000, 7), 0),
        w("empty.txt", Vec::new(), 0),
        w("stored.txt", text_bytes(5000), 0),
        w("forced.bin", noise(3000, 9), 8),
        w("logs_pictures/12/caf\u{e9} \u{2615}.jpg", noise(700, 3), -1),
        w("from/disk.txt", text_bytes(9000), 8),
        w("back/slash.txt", text_bytes(100), -1),
    ]
}

fn write_members(zip: &mut Writer, want: &[Want], from_disk: &str) -> bool {
    let _ = std::fs::write(from_disk, &want[6].data);
    zip.add(&want[0].name, &want[0].data, Method::Auto, 6)
        && zip.add(&want[1].name, &want[1].data, Method::Auto, 6)
        && zip.add(&want[2].name, &want[2].data, Method::Auto, 6)
        && zip.add(&want[3].name, &want[3].data, Method::Store, 6)
        && zip.add(&want[4].name, &want[4].data, Method::Deflate, 6)
        && zip.add(&want[5].name, &want[5].data, Method::Auto, 6)
        && zip.add_dir("profiles_pictures")
        && zip.add_file(&want[6].name, from_disk, Method::Auto, 6)
        && zip.add("back\\slash.txt", &want[7].data, Method::Auto, 6)
}

fn read_back(path: &str, want: &[Want], tag: &str) {
    let mut a = Archive::new();
    expect2!(a.open(path), format!("{tag}: the reader opens it ({})", a.error()));
    expect2!(a.count() == want.len() + 1, format!("{tag}: every member is listed"));
    for w in want {
        let Some(i) = a.find(&w.name) else {
            expect2!(false, format!("{tag}: finds {}", w.name));
            continue;
        };
        let e = a.entries()[i].clone();
        let mut got = Vec::new();
        expect2!(a.read(i, &mut got, 0), format!("{tag}: reads {} ({})", w.name, a.error()));
        expect2!(got == w.data, format!("{tag}: the bytes of {}", w.name));
        expect2!(e.size == w.data.len() as u64, format!("{tag}: the size of {}", w.name));
        expect2!(e.crc32 == if w.data.is_empty() { 0 } else { crc32(&w.data, 0) }, format!("{tag}: the CRC of {}", w.name));
        if w.method >= 0 {
            expect2!(e.method as i32 == w.method, format!("{tag}: the method of {}", w.name));
        }
    }
    let d = a.find("profiles_pictures/");
    expect2!(d.is_some_and(|d| a.entries()[d].is_dir), format!("{tag}: the directory"));
    if let Some(big) = a.find("rows.db") {
        expect2!(a.entries()[big].compressed_size < 20000, format!("{tag}: text deflates well"));
    }
}

rdil_test!(ZipWrite, crc32_pieces, {
    // The standard check value, and a buffer taken in pieces of every length (across the
    // eight-byte steps) giving what it gives whole.
    compare!(crc32(b"123456789", 0), 0xCBF4_3926);
    let b: Vec<u8> = (0..301u32).map(|i| (i * 131 + 7) as u8).collect();
    let whole = crc32(&b, 0);
    expect!((0..=b.len()).all(|cut| crc32(&b[cut..], crc32(&b[..cut], 0)) == whole));
});

rdil_test!(ZipWrite, errors, {
    let mut z = Writer::new();
    expect2!(!z.add("a", b"x", Method::Auto, 6), "add before open fails");
    expect2!(!z.error().is_empty(), "and says why");
    verify!(z.open(&at("zw-errors.zip"), false));
    expect2!(!z.add("", b"x", Method::Auto, 6), "an empty name fails");
    let mut z2 = Writer::new();
    verify!(z2.open(&at("zw-errors2.zip"), false));
    expect2!(!z2.add_file("x", &at("no-such-file.bin"), Method::Auto, 6), "a missing file fails");
    z2.close();
});

rdil_test!(ZipWrite, plain_and_zip64_round_trip, {
    let want = wants();
    for (name, z64) in [("zw-plain.zip", false), ("zw-zip64.zip", true)] {
        let mut zip = Writer::new();
        verify2!(zip.open(&at(name), z64), format!("open {name}"));
        verify2!(write_members(&mut zip, &want, &at("zw-disk.txt")), format!("{name}: the members ({})", zip.error()));
        verify2!(zip.close(), format!("close {name} ({})", zip.error()));
        read_back(&at(name), &want, name);
    }
});

rdil_test!(ZipWrite, seventy_thousand_members, {
    let mut zip = Writer::new();
    verify!(zip.open(&at("zw-many.zip"), false));
    let mut ok = true;
    for i in 0..70000 {
        ok = zip.add(&format!("m/{i}"), (i * 7).to_string().as_bytes(), Method::Auto, 6) && ok;
    }
    expect2!(ok, "70000 members added");
    verify2!(zip.close(), format!("close many ({})", zip.error()));
    let mut a = Archive::new();
    verify2!(a.open(&at("zw-many.zip")), format!("the reader opens 70000 members ({})", a.error()));
    compare!(a.count(), 70000);
    let mut got = Vec::new();
    expect2!(a.read_named("m/69999", &mut got, 0) && got == (69999 * 7).to_string().into_bytes(), "and reads the last");
});

// A ZIP64 archive behind a 100-byte stub (a self-extractor).
rdil_test!(ZipWrite, a_zip64_archive_behind_a_stub, {
    let want = wants();
    {
        let mut zip = Writer::new();
        verify!(zip.open(&at("zw-stub64.zip"), true));
        verify!(write_members(&mut zip, &want, &at("zw-disk2.txt")));
        verify!(zip.close());
    }
    let mut z = vec![0x4d; 100];
    z.extend(std::fs::read(at("zw-stub64.zip")).unwrap_or_default());
    let mut a = Archive::new();
    verify2!(a.open_memory(&z), format!("a ZIP64 archive behind a stub opens ({})", a.error()));
    let mut got = Vec::new();
    expect2!(a.read_named("stored.txt", &mut got, 0) && got == want[3].data, "and reads a member from it");
});

// Exactly 65535 members under the classic end record alone: Python's zipfile writes this.
rdil_test!(ZipWrite, sixty_five_thousand_five_hundred_thirty_five_classic, {
    let (mut z, mut cd) = (Vec::new(), Vec::new());
    let u16 = |b: &mut Bytes, v: u32| b.extend_from_slice(&(v as u16).to_le_bytes());
    let u32 = |b: &mut Bytes, v: u32| b.extend_from_slice(&v.to_le_bytes());
    for i in 0..65535 {
        let name = format!("m{i}");
        let off = z.len() as u32;
        u32(&mut z, 0x0403_4b50);
        for v in [20, 0, 0, 0, 0x21] {
            u16(&mut z, v);
        }
        for _ in 0..3 {
            u32(&mut z, 0);
        }
        u16(&mut z, name.len() as u32);
        u16(&mut z, 0);
        z.extend_from_slice(name.as_bytes());
        u32(&mut cd, 0x0201_4b50);
        for v in [20, 20, 0, 0, 0, 0x21] {
            u16(&mut cd, v);
        }
        for _ in 0..3 {
            u32(&mut cd, 0);
        }
        u16(&mut cd, name.len() as u32);
        for _ in 0..4 {
            u16(&mut cd, 0);
        }
        u32(&mut cd, 0);
        u32(&mut cd, off);
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_off = z.len() as u32;
    z.extend_from_slice(&cd);
    let end = |b: &mut Bytes, off: u32| {
        u32(b, 0x0605_4b50);
        for v in [0, 0, 0xFFFF, 0xFFFF] {
            u16(b, v);
        }
        u32(b, cd.len() as u32);
        u32(b, off);
        u16(b, 0);
    };
    let mut classic = z.clone();
    end(&mut classic, cd_off);
    let mut a = Archive::new();
    verify2!(a.open_memory(&classic), format!("65535 members, no ZIP64 record, opens ({})", a.error()));
    compare!(a.count(), 65535);
    expect2!(a.find("m65534").is_some(), "and finds the last");
    // The offset at the sentinel and no ZIP64 record to say more is damaged.
    let mut bad = z.clone();
    end(&mut bad, 0xFFFF_FFFF);
    let mut b = Archive::new();
    expect2!(!b.open_memory(&bad), "an offset of 0xFFFFFFFF with no ZIP64 record is refused");
});

// Review 2026-11-21c: a file past 16 MB is streamed 4 MB at a time, its header patched
// after -- deflated as one stream of parts (text), stored when its first part does not
// shrink (noise), and with ZIP64 forced.
rdil_test!(ZipWrite, big_files_are_streamed, {
    let mut text = Vec::new();
    let mut i = 0usize;
    while text.len() < (21 << 20) + 12345 {
        text.extend_from_slice(format!("row {i} sample {}\n", i * 31 % 977).as_bytes());
        i += 1;
    }
    let mut x: u32 = 12345;
    let noise: Bytes = (0..(17 << 20) + 7)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    let _ = std::fs::write(at("zw-big-text.txt"), &text);
    let _ = std::fs::write(at("zw-big-noise.bin"), &noise);
    for (name, z64) in [("zw-stream.zip", false), ("zw-stream64.zip", true)] {
        let path = at(name);
        let mut zip = Writer::new();
        verify2!(zip.open(&path, z64), format!("{name}: open"));
        expect2!(zip.add("small.txt", b"before", Method::Auto, 6), format!("{name}: a member before"));
        expect2!(zip.add_file("big/text.txt", &at("zw-big-text.txt"), Method::Auto, 6), format!("{name}: a big text file"));
        expect2!(zip.add_file("big/noise.bin", &at("zw-big-noise.bin"), Method::Auto, 6), format!("{name}: a big noise file"));
        expect2!(zip.add_file("big/forced.txt", &at("zw-big-text.txt"), Method::Deflate, 6), format!("{name}: deflate forced"));
        expect2!(zip.add("after.txt", b"after", Method::Auto, 6), format!("{name}: a member after"));
        verify2!(zip.close(), format!("{name}: close ({})", zip.error()));
        let mut a = Archive::new();
        verify2!(a.open(&path), format!("{name}: the reader opens it ({})", a.error()));
        let mut got = Vec::new();
        expect2!(a.read_named("big/text.txt", &mut got, 0) && got == text, format!("{name}: big text reads back"));
        expect2!(a.read_named("big/forced.txt", &mut got, 0) && got == text, format!("{name}: forced deflate reads back"));
        expect2!(a.read_named("big/noise.bin", &mut got, 0) && got == noise, format!("{name}: big noise reads back"));
        expect2!(a.read_named("after.txt", &mut got, 0) && got == b"after", format!("{name}: the member after"));
        let t = a.find("big/text.txt").map(|t| a.entries()[t].clone());
        let n = a.find("big/noise.bin").map(|n| a.entries()[n].clone());
        expect2!(t.is_some_and(|t| t.method == 8 && t.compressed_size < text.len() as u64 / 3), format!("{name}: big text is deflated"));
        expect2!(n.is_some_and(|n| n.method == 0), format!("{name}: big noise is stored"));
    }
});

// The second opinion: Python's zipfile, which shares nothing with rdil.
rdil_test!(ZipWrite, python_zipfile_agrees, {
    let Ok(out) = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" }).arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("second-opinion.py")).current_dir(work()).output() else {
        skip!("no python on the PATH");
    };
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    verify2!(out.status.success(), text);
    expect2!(text.contains("second opinion: ok"), text);
});

rdil_test_main!();
