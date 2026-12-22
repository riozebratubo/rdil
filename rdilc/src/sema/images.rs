//! An Image whose source is a literal (dil_sema.cpp 16860..17066): resolve_image(). (reads(),
//! just above it in dilc, is in models.rs.)
//!
//! The file is read now, decoded, and the binary made to carry either its pixels or the
//! file itself. A picture is embedded as RGBA when that is small in absolute terms, or not
//! much larger than the file it came from; anything else goes in as the file and is decoded
//! once, the first time it is drawn. A 16x16 chevron is 1 KB of pixels and is not worth
//! decoding; a 240x80 banner is 77 KB of pixels against 3 KB of PNG and very much is.
//! `decode:` overrides the choice.

use super::run::Sema;
use crate::ast::*;
use rdil_image::{ImageKind, image_kind, image_kind_name};
use std::rc::Rc;

/// The threshold, in bytes, under which pixels always win, and the factor above it.
const ALWAYS_PIXELS: usize = 4096;
const FACTOR: usize = 2;

impl Sema<'_> {
    pub fn resolve_image(&mut self, f: &mut File, e: ElemId, v: &Expr) {
        // An imported component's images belong to the run that compiles its own file: that
        // run embeds them and lists them for packing.
        let comp = self.info().comp;
        if comp.is_some_and(|c| f.components[c.idx()].imported) {
            return;
        }
        let path = v.text.clone();
        if path.is_empty() {
            self.d.error(v.loc, "an image needs a source; \"\" names no file");
            return;
        }
        // `image://name/id` is a provider's, and `file://` a file on the device that the app
        // finds while it runs: neither has anything to read at build time or to pack.
        if path.starts_with("image://") || path.starts_with("file://") {
            return;
        }
        // A leading backslash is the root of the drive, or a share, on Windows (review
        // 2026-11-08).
        let b = path.as_bytes();
        if path.contains("..") || b[0] == b'/' || b[0] == b'\\' || (b.len() > 1 && b[1] == b':') {
            self.d.error(
                v.loc,
                format!("'{path}' has to be a path under the .dil's own directory: it is packed into the app beside it, and an absolute path or one climbing out has nowhere to be packed"),
            );
            return;
        }
        let dir = comp.map(|c| f.components[c.idx()].dir.clone()).unwrap_or_default();
        let file = if dir.is_empty() { path.clone() } else { format!("{dir}/{path}") };

        let png = match std::fs::read(&file) {
            Ok(d) if !d.is_empty() => d,
            _ => {
                self.d.error(v.loc, format!("there is no image at '{file}'"));
                return;
            }
        };

        // An SVG is not a picture the device decodes: rdilc compiles it to the paths it
        // draws and carries those, at whatever size it is shown.
        if path.len() > 4 && path.ends_with(".svg") {
            match crate::svg::compile_svg(&png) {
                Ok(icon) => {
                    let x = f.elem_mut(e);
                    x.image_path = path;
                    x.image_file = file;
                    x.image_w = icon.width as i32;
                    x.image_h = icon.height as i32;
                    x.image_svg = Some(Rc::new(icon));
                }
                Err(why) => self.d.error(v.loc, format!("{file}: {why}")),
            }
            return;
        }

        // PNG is decoded here so that rdilc can choose between the pixels and the file; a
        // JPEG or a GIF is always carried as it is -- a photo's pixels are many times its
        // file, and an animation is not one picture at all -- so only its size is read out.
        // WebP, AVIF and HEIC are carried as they are too, their sizes read from their
        // headers, and only in an app that asked for them (dil_app's IMAGE_* words).
        let kind = image_kind(&png);
        let a_or_an = if kind == ImageKind::Avif { "n " } else { " " };
        let mut rgba = Vec::new();
        let (w, h);
        let mut encoded_only = false;
        let cannot = |s: &mut Sema, why: String| s.d.error(v.loc, format!("'{file}' cannot be read: {why}"));

        if matches!(kind, ImageKind::Webp | ImageKind::Avif | ImageKind::Heic) {
            let word = match kind {
                ImageKind::Webp => "webp",
                ImageKind::Avif => "avif",
                _ => "heic",
            };
            if !crate::loader::settings().image_formats.iter().any(|x| x == word) {
                self.d.error(
                    v.loc,
                    format!("'{file}' is a{a_or_an}{}, which this app has not asked for: turn on the `image_{word}` feature in Cargo.toml (DIL's IMAGE_{})", image_kind_name(kind), word.to_ascii_uppercase()),
                );
                return;
            }
            let info = if kind == ImageKind::Webp { rdil_image::webp::webp_info(&png) } else { rdil_image::heif::info(&png) };
            match info {
                Ok(i) => (w, h) = (i.width, i.height),
                Err(why) => return cannot(self, why),
            }
            encoded_only = true;
        } else if rdil_image::jpeg::is_jpeg(&png) {
            match rdil_image::jpeg::decode_jpeg(&png, 0, 0) {
                Ok(d) => (w, h) = (d.width, d.height),
                Err(why) => return cannot(self, why),
            }
            encoded_only = true;
        } else if rdil_image::gif::is_gif(&png) {
            match rdil_image::gif::decode_gif(&png, 1) {
                Ok(d) => (w, h) = (d.width, d.height),
                Err(why) => return cannot(self, why),
            }
            encoded_only = true;
        } else {
            match rdil_image::png::decode_png(&png) {
                Ok(d) => {
                    (w, h) = (d.width, d.height);
                    rgba = d.rgba;
                }
                Err(why) => return cannot(self, why),
            }
        }

        // `decode:` is read here rather than left to the assignment loop, which walks the
        // element's properties in the order they were written: `decode` after `source` would
        // otherwise arrive too late to matter.
        let mut force = f.elem(e).image_force;
        for other in &f.elem(e).props {
            if other.name == "decode"
                && let Some(ov) = other.value.as_deref()
                && ov.kind == ExprKind::StringLit
            {
                force = match ov.text.as_str() {
                    "build" => b'b',
                    "load" => b'l',
                    _ => force,
                };
            }
        }
        if encoded_only && force == b'b' {
            self.d.error(v.loc, format!("'{file}' is a{a_or_an}{}, which DIL carries as it is; decode: \"build\" is for a PNG", image_kind_name(kind)));
            return;
        }
        let pixels = if encoded_only {
            false
        } else if force == b'b' {
            true
        } else if force == b'l' {
            false
        } else {
            rgba.len() <= ALWAYS_PIXELS || rgba.len() <= png.len() * FACTOR
        };

        let asset = ImageAsset { path: path.clone(), file: file.clone(), width: w, height: h, pixels: rgba.len(), encoded: png.len(), embedded_rgba: pixels };
        let x = f.elem_mut(e);
        x.image_path = path;
        x.image_file = file;
        x.image_rgba = pixels;
        x.image_w = w;
        x.image_h = h;
        x.image_data = if pixels { rgba } else { png };

        // Several Images may name the same file; the build packs it once.
        if !f.images.iter().any(|seen| seen.path == asset.path && seen.embedded_rgba == asset.embedded_rgba) {
            f.images.push(asset);
        }
    }
}
