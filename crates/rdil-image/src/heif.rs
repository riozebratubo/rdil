//! The HEIF container, AVIF's and HEIC's (dil_heif.cpp): ISO/IEC 14496-12 boxes and the
//! ISO/IEC 23008-12 items and properties built on them -- ftyp, meta (hdlr, pitm, iinf/infe,
//! iloc, iref, iprp/ipco/ipma, idat), and moov's tracks (tkhd, tref, mdia/mdhd/hdlr, stbl's
//! stsd, stts, stsc, stsz, stco/co64). Anything else is skipped.
//!
//! The pictures inside are decoded by the platforms; this is what reads
//! where they are and what size they show at, which rdilc asks of one (info).
//!
//! Every position here (a box's body, a property's config, idat) is an offset into the
//! file's bytes.

const MAX_ITEMS: usize = 4096;
const MAX_SAMPLES: usize = 1 << 20;
/// iloc's extents, all items together. With offset and length sizes of 0 an extent takes
/// no bytes of the file, so the count alone has to be bounded.
const MAX_EXTENTS: usize = 1 << 16;

#[derive(Clone, Copy)]
struct Reader<'a> {
    d: &'a [u8],
    p: usize,
    end: usize,
    bad: bool,
}

impl<'a> Reader<'a> {
    fn new(d: &'a [u8], at: usize, len: usize) -> Self {
        Reader { d, p: at, end: at + len, bad: false }
    }
    fn of(d: &'a [u8], b: &BoxAt) -> Self {
        Reader::new(d, b.body, b.len)
    }
    fn left(&self) -> usize {
        self.end - self.p
    }
    fn has(&self, n: usize) -> bool {
        self.left() >= n
    }
    fn un(&mut self, bytes: usize) -> u64 {
        if !self.has(bytes) {
            self.bad = true;
            self.p = self.end;
            return 0;
        }
        let mut v = 0u64;
        for _ in 0..bytes {
            v = (v << 8) | self.d[self.p] as u64;
            self.p += 1;
        }
        v
    }
    fn u8(&mut self) -> u8 {
        self.un(1) as u8
    }
    fn u16(&mut self) -> u16 {
        self.un(2) as u16
    }
    fn u32(&mut self) -> u32 {
        self.un(4) as u32
    }
    fn u64(&mut self) -> u64 {
        self.un(8)
    }
    fn skip(&mut self, n: usize) {
        if !self.has(n) {
            self.bad = true;
            self.p = self.end;
            return;
        }
        self.p += n;
    }
    fn cstring(&mut self) -> String {
        let mut s = String::new();
        while self.p < self.end && self.d[self.p] != 0 {
            s.push(self.d[self.p] as char);
            self.p += 1;
        }
        if self.p < self.end {
            self.p += 1;
        }
        s
    }
    /// A FullBox's version and flags, read off the front of its body.
    fn full(&mut self) -> (u32, u32) {
        let v = self.u32();
        (v >> 24, v & 0xFF_FFFF)
    }
    fn next_box(&mut self) -> Option<BoxAt> {
        if !self.has(8) {
            return None;
        }
        let start = self.p;
        let mut size = self.u32() as u64;
        let mut ty = [0u8; 4];
        ty.copy_from_slice(&self.d[self.p..self.p + 4]);
        self.p += 4;
        let mut header = 8u64;
        if size == 1 {
            size = self.u64();
            header = 16;
        } else if size == 0 {
            size = (self.end - start) as u64;
        }
        if self.bad || size < header || size - header > (self.end - start) as u64 - header {
            self.bad = true;
            return None;
        }
        let b = BoxAt { ty, body: start + header as usize, len: (size - header) as usize };
        self.p = b.body + b.len;
        Some(b)
    }
}

#[derive(Clone, Copy, Debug)]
struct BoxAt {
    ty: [u8; 4],
    body: usize,
    len: usize,
}

impl BoxAt {
    fn is(&self, t: &[u8; 4]) -> bool {
        &self.ty == t
    }
}

#[derive(Clone, Debug)]
pub struct Props {
    /// ispe
    pub width: u32,
    pub height: u32,
    pub has_size: bool,
    /// av1C or hvcC, as the box holds it: (offset, length)
    pub config: Option<(usize, usize)>,
    /// pixi's first channel, 0 if absent
    pub depth: i32,
    /// colr nclx: CICP colour description
    pub has_nclx: bool,
    pub primaries: i32,
    pub transfer: i32,
    pub matrix: i32,
    pub full_range: bool,
    /// irot: quarter turns, anticlockwise
    pub rotation: i32,
    /// imir: 0 top and bottom swap, 1 left and right; -1 none
    pub mirror: i32,
    /// clap: the clean aperture, as fractions: width n/d, height n/d, x offset n/d, y
    /// offset n/d
    pub has_clap: bool,
    pub clap: [i64; 8],
    /// auxC / auxi: what an auxiliary picture is
    pub aux_type: String,
}

impl Default for Props {
    fn default() -> Self {
        Props {
            width: 0,
            height: 0,
            has_size: false,
            config: None,
            depth: 0,
            has_nclx: false,
            primaries: 2,
            transfer: 2,
            matrix: 2,
            full_range: false,
            rotation: 0,
            mirror: -1,
            has_clap: false,
            clap: [0; 8],
            aux_type: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Extent {
    pub offset: u64,
    pub length: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub id: u32,
    /// "av01", "hvc1", "grid", "Exif", ...
    pub ty: [u8; 4],
    pub hidden: bool,
    /// 0: in the file, 1: in idat
    pub construction: i32,
    pub base_offset: u64,
    pub extents: Vec<Extent>,
    pub props: Props,
    /// dimg: what a grid is made of, row by row
    pub tiles: Vec<u32>,
    /// auxl: this pictures something about that item
    pub aux_of: u32,
    /// prem: this item's colour is premultiplied by that one
    pub prem_by: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub offset: u64,
    pub size: u32,
    /// in the track's timescale
    pub duration: u32,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub id: u32,
    /// "pict", "vide", "auxv"
    pub handler: [u8; 4],
    pub timescale: u32,
    /// tref auxl: an auxiliary track of that one
    pub aux_of: u32,
    /// from the sample entry
    pub props: Props,
    /// "av01", "hvc1"
    pub coding: [u8; 4],
    pub samples: Vec<Sample>,
}

impl Default for Track {
    fn default() -> Self {
        Track { id: 0, handler: [0; 4], timescale: 1, aux_of: 0, props: Props::default(), coding: [0; 4], samples: Vec::new() }
    }
}

#[derive(Clone, Debug, Default)]
pub struct File {
    /// from ftyp's brands
    pub avif: bool,
    pub heic: bool,
    /// "avis" / "msf1": an image sequence
    pub sequence: bool,
    pub primary: u32,
    pub items: Vec<Item>,
    /// (offset, length)
    pub idat: Option<(usize, usize)>,
    pub tracks: Vec<Track>,
}

pub fn is_alpha_type(t: &str) -> bool {
    t == "urn:mpeg:mpegB:cicp:systems:auxiliary:alpha" || t == "urn:mpeg:hevc:2015:auxid:1"
}

impl File {
    pub fn item(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|x| x.id == id)
    }
    /// The auxiliary item holding `id`'s alpha, if there is one.
    pub fn alpha_of(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|x| x.aux_of == id && is_alpha_type(&x.props.aux_type))
    }
    /// The track a sequence is shown from (a picture track that is not auxiliary).
    pub fn picture_track(&self) -> Option<&Track> {
        self.tracks.iter().find(|t| t.aux_of == 0 && (&t.handler == b"pict" || &t.handler == b"vide"))
    }
    pub fn alpha_track_of(&self, id: u32) -> Option<&Track> {
        self.tracks.iter().find(|t| t.aux_of == id && (is_alpha_type(&t.props.aux_type) || &t.handler == b"auxv"))
    }
}

fn parse_prop(d: &[u8], b: &BoxAt, p: &mut Props) {
    let mut r = Reader::of(d, b);
    match &b.ty {
        b"ispe" => {
            r.full();
            p.width = r.u32();
            p.height = r.u32();
            p.has_size = !r.bad;
        }
        b"av1C" | b"hvcC" => p.config = Some((b.body, b.len)),
        b"pixi" => {
            r.full();
            if r.u8() > 0 {
                p.depth = r.u8() as i32;
            }
        }
        b"colr" => {
            if b.len >= 4 && &d[b.body..b.body + 4] == b"nclx" {
                r.skip(4);
                p.primaries = r.u16() as i32;
                p.transfer = r.u16() as i32;
                p.matrix = r.u16() as i32;
                p.full_range = r.u8() & 0x80 != 0;
                p.has_nclx = !r.bad;
            }
        }
        b"irot" => p.rotation = (r.u8() & 3) as i32,
        b"imir" => p.mirror = (r.u8() & 1) as i32,
        b"clap" => {
            for (i, v) in p.clap.iter_mut().enumerate() {
                let x = r.u32();
                // Widths and heights are unsigned; the offsets' numerators are signed.
                *v = if i == 4 || i == 6 { x as i32 as i64 } else { x as i64 };
            }
            p.has_clap = !r.bad && p.clap[1] != 0 && p.clap[3] != 0 && p.clap[5] != 0 && p.clap[7] != 0;
        }
        b"auxC" => {
            r.full();
            p.aux_type = r.cstring();
        }
        _ => {}
    }
}

fn find_or_add(items: &mut Vec<Item>, id: u32) -> Option<&mut Item> {
    if let Some(i) = items.iter().position(|x| x.id == id) {
        return Some(&mut items[i]);
    }
    if items.len() >= MAX_ITEMS {
        return None;
    }
    items.push(Item { id, ..Item::default() });
    items.last_mut()
}

fn parse_iloc(d: &[u8], b: &BoxAt, items: &mut Vec<Item>) {
    let mut r = Reader::of(d, b);
    let (version, _) = r.full();
    let (a, c) = (r.u8(), r.u8());
    let (offset_size, length_size, base_size) = ((a >> 4) as usize, (a & 15) as usize, (c >> 4) as usize);
    let index_size = if version == 1 || version == 2 { (c & 15) as usize } else { 0 };
    let count = if version < 2 { r.u16() as u32 } else { r.u32() };
    let mut total: usize = items.iter().map(|x| x.extents.len()).sum();
    let mut i = 0;
    while i < count && !r.bad {
        i += 1;
        let id = if version < 2 { r.u16() as u32 } else { r.u32() };
        let construction = if version == 1 || version == 2 { (r.u16() & 15) as i32 } else { 0 };
        r.u16(); // data_reference_index
        let base = r.un(base_size);
        let extents = r.u16();
        total += extents as usize;
        if total > MAX_EXTENTS {
            break; // what is read so far stays; an item with no extents reads as missing
        }
        // (dilc's lookup takes the last item with the id; ids are unique once added)
        let at = items.iter().rposition(|x| x.id == id).or_else(|| {
            (items.len() < MAX_ITEMS).then(|| {
                items.push(Item { id, ..Item::default() });
                items.len() - 1
            })
        });
        let mut e = 0;
        while e < extents && !r.bad {
            e += 1;
            if index_size != 0 {
                r.un(index_size);
            }
            let x = Extent { offset: r.un(offset_size), length: r.un(length_size) };
            if let Some(at) = at {
                items[at].extents.push(x);
            }
        }
        if let Some(at) = at {
            items[at].construction = construction;
            items[at].base_offset = base;
        }
    }
}

fn parse_meta(d: &[u8], meta: &BoxAt, f: &mut File) {
    let mut r = Reader::of(d, meta);
    r.full();
    let mut props: Vec<BoxAt> = Vec::new(); // ipco's, in order; ipma indexes them from 1
    let mut assoc: Vec<(u32, Vec<usize>)> = Vec::new();

    while let Some(b) = r.next_box() {
        let mut br = Reader::of(d, &b);
        match &b.ty {
            b"pitm" => {
                let (ver, _) = br.full();
                f.primary = if ver == 0 { br.u16() as u32 } else { br.u32() };
            }
            b"iinf" => {
                let (ver, _) = br.full();
                if ver == 0 {
                    br.u16();
                } else {
                    br.u32();
                }
                while let Some(e) = br.next_box() {
                    if !e.is(b"infe") {
                        continue;
                    }
                    let mut er = Reader::of(d, &e);
                    let (ev, efl) = er.full();
                    if ev < 2 {
                        continue;
                    }
                    let id = if ev == 2 { er.u16() as u32 } else { er.u32() };
                    er.u16(); // protection index
                    let has4 = er.has(4);
                    let p = er.p;
                    if let Some(it) = find_or_add(&mut f.items, id)
                        && has4
                    {
                        it.ty.copy_from_slice(&d[p..p + 4]);
                        it.hidden = efl & 1 != 0;
                    }
                }
            }
            b"iloc" => parse_iloc(d, &b, &mut f.items),
            b"iref" => {
                let (ver, _) = br.full();
                while let Some(rb) = br.next_box() {
                    let mut rr = Reader::of(d, &rb);
                    let from = if ver == 0 { rr.u16() as u32 } else { rr.u32() };
                    let n = rr.u16();
                    let mut to = Vec::new();
                    let mut i = 0;
                    while i < n && !rr.bad {
                        i += 1;
                        to.push(if ver == 0 { rr.u16() as u32 } else { rr.u32() });
                    }
                    if rr.bad {
                        continue;
                    }
                    let Some(it) = find_or_add(&mut f.items, from) else { continue };
                    if rb.is(b"dimg") {
                        it.tiles = to;
                    } else if rb.is(b"auxl") && !to.is_empty() {
                        it.aux_of = to[0];
                    } else if rb.is(b"prem") && !to.is_empty() {
                        it.prem_by = to[0];
                    }
                }
            }
            b"iprp" => {
                while let Some(pb) = br.next_box() {
                    let mut pr = Reader::of(d, &pb);
                    if pb.is(b"ipco") {
                        while let Some(prop) = pr.next_box() {
                            props.push(prop);
                        }
                    } else if pb.is(b"ipma") {
                        let (ver, fls) = pr.full();
                        let n = pr.u32();
                        let mut i = 0;
                        while i < n && !pr.bad && assoc.len() < MAX_ITEMS {
                            i += 1;
                            let item = if ver < 1 { pr.u16() as u32 } else { pr.u32() };
                            let count = pr.u8();
                            let mut ps = Vec::new();
                            let mut k = 0;
                            while k < count && !pr.bad {
                                k += 1;
                                ps.push(if fls & 1 != 0 { (pr.u16() & 0x7FFF) as usize } else { (pr.u8() & 0x7F) as usize });
                            }
                            assoc.push((item, ps));
                        }
                    }
                }
            }
            b"idat" => f.idat = Some((b.body, b.len)),
            _ => {}
        }
    }

    for (item, ps) in &assoc {
        let Some(at) = f.items.iter().rposition(|x| x.id == *item) else { continue };
        for &k in ps {
            if k >= 1 && k <= props.len() {
                parse_prop(d, &props[k - 1], &mut f.items[at].props);
            }
        }
    }
}

/// A visual sample entry's own fields, then its boxes (av1C, colr, auxi, ...).
fn parse_sample_entry(d: &[u8], e: &BoxAt, t: &mut Track) {
    t.coding = e.ty;
    let mut r = Reader::of(d, e);
    r.skip(24); // reserved, the data reference, pre-defined
    let (w, h) = (r.u16() as u32, r.u16() as u32);
    r.skip(50); // the rest of the fixed part of a VisualSampleEntry
    if r.bad {
        return;
    }
    if w != 0 && h != 0 {
        t.props.width = w;
        t.props.height = h;
        t.props.has_size = true;
    }
    while let Some(b) = r.next_box() {
        if b.is(b"auxi") {
            let mut ar = Reader::of(d, &b);
            ar.full();
            t.props.aux_type = ar.cstring();
        } else {
            parse_prop(d, &b, &mut t.props);
        }
    }
}

fn parse_stbl(d: &[u8], stbl: &BoxAt, t: &mut Track) {
    let mut r = Reader::of(d, stbl);
    let (mut sizes, mut chunks, mut runs, mut durations) = (Vec::<u32>::new(), Vec::<u64>::new(), Vec::<(u32, u32)>::new(), Vec::<u32>::new());
    while let Some(b) = r.next_box() {
        let mut br = Reader::of(d, &b);
        match &b.ty {
            b"stsd" => {
                br.full();
                br.u32();
                if let Some(e) = br.next_box() {
                    parse_sample_entry(d, &e, t);
                }
            }
            b"stts" => {
                br.full();
                let n = br.u32();
                let mut i = 0;
                while i < n && !br.bad {
                    i += 1;
                    let (count, delta) = (br.u32(), br.u32());
                    let mut k = 0;
                    while k < count && durations.len() < MAX_SAMPLES {
                        k += 1;
                        durations.push(delta);
                    }
                }
            }
            b"stsc" => {
                br.full();
                let n = br.u32();
                let mut i = 0;
                while i < n && !br.bad && runs.len() < MAX_SAMPLES {
                    i += 1;
                    let (first, per) = (br.u32(), br.u32());
                    br.u32();
                    runs.push((first, per));
                }
            }
            b"stsz" => {
                br.full();
                let (fixed, n) = (br.u32(), br.u32());
                let mut i = 0;
                while i < n && !br.bad && sizes.len() < MAX_SAMPLES {
                    i += 1;
                    sizes.push(if fixed != 0 { fixed } else { br.u32() });
                }
            }
            b"stco" | b"co64" => {
                br.full();
                let n = br.u32();
                let wide = b.is(b"co64");
                let mut i = 0;
                while i < n && !br.bad && chunks.len() < MAX_SAMPLES {
                    i += 1;
                    chunks.push(if wide { br.u64() } else { br.u32() as u64 });
                }
            }
            _ => {}
        }
    }

    // Samples lie in chunks, so many to a chunk as stsc says from each chunk it names on:
    // the last run, in the box's order, that starts at or before the chunk. The runs sorted
    // by where they start, walked alongside the chunks.
    let mut by_start: Vec<usize> = (0..runs.len()).collect();
    by_start.sort_by_key(|&a| runs[a].0); // stable
    let (mut next_run, mut last_run, mut s) = (0usize, None::<usize>, 0usize);
    for (ci, &chunk) in chunks.iter().enumerate() {
        if s >= sizes.len() {
            break;
        }
        while next_run < by_start.len() && runs[by_start[next_run]].0 as usize <= ci + 1 {
            if last_run.is_none_or(|l| by_start[next_run] > l) {
                last_run = Some(by_start[next_run]);
            }
            next_run += 1;
        }
        let per = last_run.map_or(0, |l| runs[l].1);
        let mut off = chunk;
        let mut k = 0;
        while k < per && s < sizes.len() {
            t.samples.push(Sample { offset: off, size: sizes[s], duration: durations.get(s).copied().unwrap_or(0) });
            off += sizes[s] as u64;
            k += 1;
            s += 1;
        }
    }
}

fn parse_trak(d: &[u8], trak: &BoxAt, f: &mut File) {
    let mut t = Track::default();
    let mut r = Reader::of(d, trak);
    while let Some(b) = r.next_box() {
        let mut br = Reader::of(d, &b);
        if b.is(b"tkhd") {
            let (v, _) = br.full();
            br.skip(if v == 1 { 16 } else { 8 });
            t.id = br.u32();
        } else if b.is(b"tref") {
            while let Some(rb) = br.next_box() {
                if rb.is(b"auxl") && rb.len >= 4 {
                    t.aux_of = Reader::of(d, &rb).u32();
                }
            }
        } else if b.is(b"mdia") {
            while let Some(mb) = br.next_box() {
                let mut mr = Reader::of(d, &mb);
                if mb.is(b"mdhd") {
                    let (v, _) = mr.full();
                    mr.skip(if v == 1 { 16 } else { 8 });
                    t.timescale = mr.u32().max(1);
                } else if mb.is(b"hdlr") {
                    mr.full();
                    mr.u32();
                    if mr.has(4) {
                        t.handler.copy_from_slice(&d[mr.p..mr.p + 4]);
                    }
                } else if mb.is(b"minf") {
                    while let Some(nb) = mr.next_box() {
                        if nb.is(b"stbl") {
                            parse_stbl(d, &nb, &mut t);
                        }
                    }
                }
            }
        }
    }
    if !t.samples.is_empty() {
        f.tracks.push(t);
    }
}

pub fn parse(data: &[u8]) -> Result<File, String> {
    let mut f = File::default();
    let mut r = Reader::new(data, 0, data.len());
    let (mut ftyp, mut meta) = (false, false);
    while let Some(b) = r.next_box() {
        if b.is(b"ftyp") {
            ftyp = true;
            let mut at = 0;
            while at + 4 <= b.len {
                if at != 4 {
                    // (4: the minor version)
                    let br = &data[b.body + at..b.body + at + 4];
                    if br == b"avif" || br == b"avis" {
                        f.avif = true;
                    }
                    if matches!(br, b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx") {
                        f.heic = true;
                    }
                    if matches!(br, b"avis" | b"msf1" | b"hevc") {
                        f.sequence = true;
                    }
                }
                at += 4;
            }
        } else if b.is(b"meta") {
            meta = true;
            parse_meta(data, &b, &mut f);
        } else if b.is(b"moov") {
            let mut mr = Reader::of(data, &b);
            while let Some(t) = mr.next_box() {
                if t.is(b"trak") {
                    parse_trak(data, &t, &mut f);
                }
            }
        }
    }
    if !ftyp {
        return Err("not a HEIF file".into());
    }
    if !meta && f.tracks.is_empty() {
        return Err("a HEIF file with no pictures in it".into());
    }
    if meta && f.item(f.primary).is_none() && f.tracks.is_empty() {
        return Err("a HEIF file whose primary picture is missing".into());
    }
    Ok(f)
}

pub fn item_bytes(f: &File, it: &Item, data: &[u8]) -> Result<Vec<u8>, String> {
    let src: &[u8] = match it.construction {
        0 => data,
        1 => f.idat.map_or(&[][..], |(at, n)| &data[at..at + n]),
        _ => return Err("a HEIF item made from other items".into()),
    };
    let missing = || Err("a HEIF item whose data is not in the file".to_string());
    let src_len = src.len() as u64;
    let mut out = Vec::new();
    for e in &it.extents {
        // Two numbers of the file's: a sum that wraps would land on the wrong bytes.
        let Some(off) = it.base_offset.checked_add(e.offset) else { return missing() };
        let mut len = e.length;
        if len == 0 && it.extents.len() == 1 {
            len = src_len.saturating_sub(off); // to the end
        }
        if (it.construction == 1 && f.idat.is_none()) || off > src_len || len > src_len - off || out.len() as u64 + len > 64 << 20 {
            return missing();
        }
        out.extend_from_slice(&src[off as usize..(off + len) as usize]);
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Grid {
    pub rows: i32,
    pub cols: i32,
    pub width: u32,
    pub height: u32,
}

pub fn parse_grid(bytes: &[u8]) -> Option<Grid> {
    let mut r = Reader::new(bytes, 0, bytes.len());
    if r.u8() != 0 {
        return None;
    }
    let wide = r.u8() & 1 != 0;
    let rows = r.u8() as i32 + 1;
    let cols = r.u8() as i32 + 1;
    let width = if wide { r.u32() } else { r.u16() as u32 };
    let height = if wide { r.u32() } else { r.u16() as u32 };
    (!r.bad && width > 0 && height > 0).then_some(Grid { rows, cols, width, height })
}

/// The bits of an HEVC NAL unit, emulation prevention bytes taken out.
struct Rbsp {
    d: Vec<u8>,
    p: usize,
    bad: bool,
}

impl Rbsp {
    fn new(nal: &[u8]) -> Rbsp {
        let mut d = Vec::with_capacity(nal.len());
        let mut zeros = 0;
        for &b in nal {
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            d.push(b);
            zeros = if b == 0 { zeros + 1 } else { 0 };
        }
        Rbsp { d, p: 0, bad: false }
    }

    fn u(&mut self, n: u32) -> u32 {
        let mut v = 0u32;
        for _ in 0..n {
            if (self.p >> 3) >= self.d.len() {
                self.bad = true;
                return 0;
            }
            v = (v << 1) | ((self.d[self.p >> 3] >> (7 - (self.p & 7))) & 1) as u32;
            self.p += 1;
        }
        v
    }

    fn ue(&mut self) -> u32 {
        let mut z = 0u32;
        while !self.bad && self.u(1) == 0 {
            z += 1;
            if z > 31 {
                self.bad = true;
                return 0;
            }
        }
        ((1u32 << z) - 1).wrapping_add(self.u(z))
    }
}

/// The colour description an HEVC configuration (hvcC) carries in its sequence parameter
/// set's VUI -- (primaries, transfer, matrix, full range): what describes a HEIC's colour
/// when it has no colr nclx box. None when the stream does not say (or says it in a way
/// this does not follow). `data` is the file `p` was read from.
pub fn hevc_colour(p: &Props, data: &[u8]) -> Option<(i32, i32, i32, bool)> {
    let (at, len) = p.config.filter(|c| c.1 >= 23)?;
    // hvcC: 22 bytes of fixed fields, then arrays of parameter set NAL units
    let mut r = Reader::new(data, at, len);
    r.skip(22);
    let arrays = r.u8();
    let mut a = 0;
    while a < arrays && !r.bad {
        a += 1;
        let ty = r.u8() & 0x3F;
        let count = r.u16();
        let mut k = 0;
        while k < count && !r.bad {
            k += 1;
            let len = r.u16() as usize;
            if !r.has(len) {
                return None;
            }
            let nal = &data[r.p..r.p + len];
            r.skip(len);
            if ty != 33 || len < 3 {
                continue; // not a sequence parameter set
            }
            let mut b = Rbsp::new(&nal[2..]);
            b.u(4);
            let max_sub = b.u(3) as usize;
            b.u(1);
            // the general profile, tier and level
            b.u(32);
            b.u(32);
            b.u(32);
            if max_sub != 0 {
                let (mut prof, mut lev) = ([false; 8], [false; 8]);
                for i in 0..max_sub {
                    prof[i] = b.u(1) != 0;
                    lev[i] = b.u(1) != 0;
                }
                for _ in max_sub..8 {
                    b.u(2);
                }
                for i in 0..max_sub {
                    if prof[i] {
                        b.u(32);
                        b.u(32);
                        b.u(24);
                    }
                    if lev[i] {
                        b.u(8);
                    }
                }
            }
            b.ue();
            if b.ue() == 3 {
                b.u(1);
            }
            b.ue();
            b.ue();
            if b.u(1) != 0 {
                for _ in 0..4 {
                    b.ue();
                }
            }
            for _ in 0..3 {
                b.ue();
            }
            let sub_info = b.u(1) != 0;
            for _ in (if sub_info { 0 } else { max_sub })..=max_sub {
                for _ in 0..3 {
                    b.ue();
                }
            }
            for _ in 0..6 {
                b.ue();
            }
            if b.u(1) != 0 && b.u(1) != 0 {
                return None; // scaling lists: not followed
            }
            b.u(1);
            b.u(1);
            if b.u(1) != 0 {
                b.u(4);
                b.u(4);
                b.ue();
                b.ue();
                b.u(1);
            }
            if b.ue() != 0 {
                return None; // short-term reference picture sets: not in a still
            }
            if b.u(1) != 0 {
                return None; // long-term references: likewise
            }
            b.u(1);
            b.u(1);
            if b.u(1) == 0 {
                return None; // no VUI
            }
            if b.u(1) != 0 && b.u(8) == 255 {
                b.u(32);
            }
            if b.u(1) != 0 {
                b.u(1);
            }
            if b.u(1) == 0 {
                return None; // no video signal type
            }
            b.u(3);
            let full_range = b.u(1) != 0;
            if b.u(1) == 0 {
                return None; // no colour description
            }
            let primaries = b.u(8) as i32;
            let transfer = b.u(8) as i32;
            let matrix = b.u(8) as i32;
            return (!b.bad).then_some((primaries, transfer, matrix, full_range));
        }
    }
    None
}

/// A decoded picture as the file means it shown: cropped to its clean aperture, turned,
/// mirrored (dil_heif.cpp's apply_transforms).
pub fn apply_transforms(p: &Props, rgba: &mut Vec<u8>, w: &mut i32, h: &mut i32) {
    if let Some((x, y, cw, ch)) = clap_rect(p, *w as u32, *h as u32)
        && (cw != *w as u32 || ch != *h as u32) {
            let (x, y, cw, ch, sw) = (x as usize, y as usize, cw as usize, ch as usize, *w as usize);
            let mut out = vec![0u8; cw * ch * 4];
            for r in 0..ch {
                out[r * cw * 4..(r + 1) * cw * 4].copy_from_slice(&rgba[((y + r) * sw + x) * 4..((y + r) * sw + x + cw) * 4]);
            }
            *rgba = out;
            *w = cw as i32;
            *h = ch as i32;
        }
    if p.rotation != 0 {
        // anticlockwise, a quarter turn at a time
        let (sw, sh) = (*w as usize, *h as usize);
        let (nw, nh) = if p.rotation & 1 != 0 { (sh, sw) } else { (sw, sh) };
        let mut out = vec![0u8; nw * nh * 4];
        for sy in 0..sh {
            for sx in 0..sw {
                let (dx, dy) = match p.rotation {
                    1 => (sy, sw - 1 - sx),
                    2 => (sw - 1 - sx, sh - 1 - sy),
                    _ => (sh - 1 - sy, sx),
                };
                out[(dy * nw + dx) * 4..(dy * nw + dx) * 4 + 4].copy_from_slice(&rgba[(sy * sw + sx) * 4..(sy * sw + sx) * 4 + 4]);
            }
        }
        *rgba = out;
        *w = nw as i32;
        *h = nh as i32;
    }
    // ISO/IEC 23008-12:2022 6.5.12: axis 0 exchanges the top and bottom parts, axis 1 the
    // left and right (Exif orientations 4 and 2)
    let (sw, sh) = (*w as usize, *h as usize);
    if p.mirror == 1 {
        for row in rgba.chunks_exact_mut(sw * 4).take(sh) {
            let (mut a, mut b) = (0, sw.saturating_sub(1));
            while a < b {
                for k in 0..4 {
                    row.swap(a * 4 + k, b * 4 + k);
                }
                a += 1;
                b -= 1;
            }
        }
    } else if p.mirror == 0 {
        let (mut a, mut b) = (0, sh.saturating_sub(1));
        while a < b {
            let (top, bottom) = rgba.split_at_mut(b * sw * 4);
            top[a * sw * 4..(a + 1) * sw * 4].swap_with_slice(&mut bottom[..sw * 4]);
            a += 1;
            b -= 1;
        }
    }
}

/// The clean aperture as a rectangle (x, y, w, h) of a `w` x `h` picture, if it is one:
/// whole pixels, inside the picture.
pub fn clap_rect(p: &Props, w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    if !p.has_clap {
        return None;
    }
    let c = &p.clap;
    if c[0] % c[1] != 0 || c[2] % c[3] != 0 {
        return None;
    }
    let (cw, ch) = (c[0] / c[1], c[2] / c[3]);
    if cw <= 0 || ch <= 0 || cw > w as i64 || ch > h as i64 {
        return None;
    }
    // The offset is of the aperture's centre from the picture's: x = off + (w - cw) / 2.
    let xp = (w - cw as u32) as u64 * c[5] as u64;
    let yp = (h - ch as u32) as u64 * c[7] as u64;
    if xp > i64::MAX as u64 / 2 || yp > i64::MAX as u64 / 2 {
        return None;
    }
    let (xn, yn) = (2 * c[4] + xp as i64, 2 * c[6] + yp as i64);
    let (xd, yd) = (2 * c[5], 2 * c[7]);
    if xn % xd != 0 || yn % yd != 0 {
        return None;
    }
    let (x, y) = (xn / xd, yn / yd);
    if x < 0 || y < 0 || x + cw > w as i64 || y + ch > h as i64 {
        return None;
    }
    Some((x as u32, y as u32, cw as u32, ch as u32))
}

/// The size a `w` x `h` picture shows at: its clean aperture, turned.
pub fn shown_size(p: &Props, w: u32, h: u32) -> (u32, u32) {
    let (sw, sh) = clap_rect(p, w, h).map_or((w, h), |(_, _, cw, ch)| (cw, ch));
    if p.rotation & 1 != 0 { (sh, sw) } else { (sw, sh) }
}

/// A HEIF file's shown size and frame count, read from its boxes alone.
pub fn info(data: &[u8]) -> Result<super::webp::Info, String> {
    let f = parse(data)?;
    let (mut w, mut h) = (0u32, 0u32);
    let it = f.item(f.primary);
    if let Some(it) = it {
        if &it.ty == b"grid" {
            let g = item_bytes(&f, it, data).ok().and_then(|b| parse_grid(&b));
            let g = match g {
                Some(g) => g,
                None => {
                    // (item_bytes's own words when it had them)
                    return Err(item_bytes(&f, it, data).err().unwrap_or_else(|| "a HEIF grid that does not read".into()));
                }
            };
            (w, h) = shown_size(&it.props, g.width, g.height);
        } else if it.props.has_size {
            (w, h) = shown_size(&it.props, it.props.width, it.props.height);
        }
    }
    let mut frames = 1;
    if let Some(t) = f.picture_track() {
        if f.sequence || it.is_none() {
            frames = t.samples.len() as i32;
        }
        if w == 0 && t.props.has_size {
            (w, h) = shown_size(&t.props, t.props.width, t.props.height);
        }
    }
    if w == 0 || h == 0 {
        return Err("a HEIF file that does not say its picture's size".into());
    }
    Ok(super::webp::Info { width: w as i32, height: h as i32, frames })
}
