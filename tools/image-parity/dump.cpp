// DIL's side of rdil-image's parity check (tools/image-parity/README.md).
//
// For every file named on stdin, one line: the path, then what DIL's decoders make of
// it -- its size and an FNV-1a hash of the RGBA, or the error -- in the format the Rust
// twin (crates/rdil-image/examples/image_dump.rs) prints. A JPEG is decoded whole and
// again shrunk to at most 64 x 64; a GIF's frames are hashed in order; a WebP or HEIF
// gives only what webp_info / heif::info read.

#include "dil/runtime/dil_avif.h"
#include "dil/runtime/dil_deflate.h"
#include "dil/runtime/dil_encode.h"
#include "dil/runtime/dil_gif.h"
#include "dil/runtime/dil_heic.h"
#include "dil/runtime/dil_heif.h"
#include "dil/runtime/dil_image_kind.h"
#include "dil/runtime/dil_jpeg.h"
#include "dil/runtime/dil_png.h"
#include "dil/runtime/dil_webp.h"

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include <iostream>
#include <memory>
#include <string>
#include <vector>

// (The decoders' messages are fixed words, never the file's bytes, so %s prints them whole.)
static uint64_t fnv(const std::vector<uint8_t>& v, uint64_t h = 1469598103934665603ull)
{
    for (uint8_t b : v)
    {
        h ^= b;
        h *= 1099511628211ull;
    }
    return h;
}

static bool read_file(const std::string& path, std::vector<uint8_t>& out)
{
    FILE* f = fopen(path.c_str(), "rb");
    if (!f)
        return false;
    uint8_t buf[65536];
    size_t  n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0)
        out.insert(out.end(), buf, buf + n);
    fclose(f);
    return true;
}

// The encoders over a picture: PNG at two levels, JPEG at three qualities (lengths and
// hashes), so the writers are compared byte for byte too.
static void encoded(const std::vector<uint8_t>& rgba, int w, int h)
{
    if (rgba.empty() || (long long)w * h > 1024 * 1024)
        return;
    for (int level : { 6, 1 })
    {
        const std::vector<uint8_t> e = dil::encode_png(rgba.data(), w, h, level);
        printf("\tp%d:%zu:%016llx", level, e.size(), (unsigned long long)fnv(e));
    }
    for (int q : { 90, 30, 100 })
    {
        const std::vector<uint8_t> e = dil::encode_jpeg(rgba.data(), w, h, q);
        printf("\tj%d:%zu:%016llx", q, e.size(), (unsigned long long)fnv(e));
    }
    // ...and the compressor over the pixels themselves, which (unlike a picture file's
    // bytes) compress: the matching and the Huffman blocks at the other levels
    const size_t n = rgba.size() < (1u << 18) ? rgba.size() : (1u << 18);
    for (int level : { 3, 9 })
    {
        const std::vector<uint8_t> e = dil::deflate::compress(rgba.data(), n, level);
        printf("\tr%d:%zu:%016llx", level, e.size(), (unsigned long long)fnv(e));
    }
}

// The compressor over a file's own bytes (the first megabyte): every kind of level, a
// part that is not the last, and zlib's framing with its Adler-32.
static void deflated(const std::vector<uint8_t>& data)
{
    const size_t n = data.size() < (1u << 20) ? data.size() : (1u << 20);
    for (int level : { 0, 1, 3, 6, 9 })
    {
        const std::vector<uint8_t> e = dil::deflate::compress(data.data(), n, level);
        printf("\tz%d:%zu:%016llx", level, e.size(), (unsigned long long)fnv(e));
    }
    const std::vector<uint8_t> part = dil::deflate::compress_part(data.data(), n, 6, false);
    const std::vector<uint8_t> zl   = dil::deflate::zlib_compress(data.data(), n, 2);
    printf("\tzp:%zu:%016llx\tzl:%zu:%016llx\ta:%08x", part.size(), (unsigned long long)fnv(part), zl.size(),
           (unsigned long long)fnv(zl), dil::deflate::adler32(data.data(), n));
}

int main()
{
    std::string path;
    while (std::getline(std::cin, path))
    {
        if (!path.empty() && path.back() == '\r')
            path.pop_back();
        if (path.empty())
            continue;
        std::vector<uint8_t> data;
        if (!read_file(path, data))
        {
            printf("%s\tunreadable\n", path.c_str());
            continue;
        }
        const dil::ImageKind kind = dil::image_kind(data.data(), data.size());
        printf("%s\t%s", path.c_str(), dil::image_kind_name(kind));
        std::string          why;
        std::vector<uint8_t> rgba;
        int                  w = 0, h = 0, frames = 0;
        switch (kind)
        {
        case dil::ImageKind::Png:
            if (dil::decode_png(data.data(), data.size(), rgba, w, h, why))
            {
                printf("\t%dx%d\t%016llx", w, h, (unsigned long long)fnv(rgba));
                encoded(rgba, w, h);
            }
            else
                printf("\terr: %s", why.c_str());
            break;
        case dil::ImageKind::Jpeg:
            for (int small = 0; small < 2; ++small)
            {
                rgba.clear();
                why.clear();
                if (dil::decode_jpeg(data.data(), data.size(), rgba, w, h, why, small ? 64 : 0, small ? 64 : 0))
                {
                    printf("\t%dx%d\t%016llx", w, h, (unsigned long long)fnv(rgba));
                    encoded(rgba, w, h);
                }
                else
                    printf("\terr: %s", why.c_str());
            }
            break;
        case dil::ImageKind::Gif:
        {
            std::vector<dil::GifFrame> fs;
            if (dil::decode_gif(data.data(), data.size(), fs, w, h, why))
            {
                uint64_t hash = 1469598103934665603ull;
                for (const dil::GifFrame& f : fs)
                {
                    hash = fnv(f.rgba, hash);
                    hash = (hash ^ (uint64_t)f.delay_ms) * 1099511628211ull;
                }
                printf("\t%dx%d\t%d\t%016llx", w, h, (int)fs.size(), (unsigned long long)hash);
            }
            else
                printf("\terr: %s", why.c_str());
            break;
        }
        case dil::ImageKind::Webp:
            if (dil::webp_info(data.data(), data.size(), w, h, frames, why))
                printf("\t%dx%d\t%d", w, h, frames);
            else
                printf("\terr: %s", why.c_str());
            break;
        case dil::ImageKind::Avif:
        {
            // the picture, then every frame of it (the first 60) through the reader
            if (dil::decode_avif(data.data(), data.size(), rgba, w, h, why))
                printf("\t%dx%d\t%016llx", w, h, (unsigned long long)fnv(rgba));
            else
                printf("\terr: %s", why.c_str());
            std::string                       why2;
            std::unique_ptr<dil::FrameReader> r = dil::open_avif(data.data(), data.size(), why2);
            if (!r)
                printf("\topen err: %s", why2.c_str());
            else
            {
                uint64_t hash = 1469598103934665603ull;
                int      n = 0;
                for (; n < r->frame_count() && n < 60; ++n)
                {
                    if (!r->next(why2))
                    {
                        printf("\tframe %d err: %s", n, why2.c_str());
                        break;
                    }
                    const std::vector<uint8_t> c(r->canvas(), r->canvas() + (size_t)r->width() * r->height() * 4);
                    hash = fnv(c, hash);
                    hash = (hash ^ (uint64_t)r->delay_ms(n)) * 1099511628211ull;
                }
                printf("\t%dx%d\t%d of %d\t%016llx", r->width(), r->height(), n, r->frame_count(), (unsigned long long)hash);
            }
        }
        // fall through
        case dil::ImageKind::Heic:
            if (kind == dil::ImageKind::Heic)
            {
                // the platform's decode (WIC), and the colour its HEVC stream declares
                if (dil::decode_heic(data.data(), data.size(), rgba, w, h, why))
                    printf("\t%dx%d\t%016llx", w, h, (unsigned long long)fnv(rgba));
                else
                    printf("\terr: %s", why.c_str());
                dil::heif::File hf;
                std::string     ignored;
                int             pr = -1, tr = -1, mx = -1;
                bool            full = false;
                const dil::heif::Item* it = dil::heif::parse(data.data(), data.size(), hf, ignored) ? hf.item(hf.primary) : nullptr;
                if (it && memcmp(it->type, "grid", 4) == 0 && !it->tiles.empty())
                    it = hf.item(it->tiles[0]);
                if (it && dil::heif::hevc_colour(it->props, pr, tr, mx, full))
                    printf("\tvui %d %d %d %d", pr, tr, mx, (int)full);
                else
                    printf("\tno vui");
            }
            if (dil::heif::info(data.data(), data.size(), w, h, frames, why))
                printf("\t%dx%d\t%d", w, h, frames);
            else
                printf("\terr: %s", why.c_str());
            break;
        default:
            break;
        }
        deflated(data);
        printf("\n");
    }
    return 0;
}
