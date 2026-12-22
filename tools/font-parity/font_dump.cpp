// DIL's side of rdil-render's font parity check (run.ps1): DIL's stb_truetype and
// stb_rect_pack, built as dil_font.cpp builds them, over every font file named on stdin.
// For each face, one line per aspect, each "<tag> <count>:<FNV-1a 64>" of a byte stream the
// Rust twin (crates/rdil-render/examples/font_dump.rs) builds the same way:
//   I  the tables found, glyph count, metrics, bounding box, units per em, name strings
//   C  the cmap: glyph of every code point below 0x3000, then every 97th up to 0x10FFFF
//   M  per sampled glyph: h metrics, box, empty
//   S  per sampled glyph: the outline's vertices
//   K  kerning (GPOS or kern, and each alone) over pairs of sampled glyphs
//   B  per sampled glyph, at 11, 14.5, 20 and 33 px: DIL's oversampled raster (2 x 1,
//      prefiltered), box, the shift, then the bitmap
//   P  per sampled glyph at 17 px, shift (0.3, 0.6): stbtt_GetGlyphBitmapSubpixel
//   D  per glyph of a smaller sample: DIL's SDF (48 px, padding 6, 128, 128 / 6)
//   R  stb_rect_pack, one rectangle a call as DIL does: every B box into 1024 x 1024 pages
// Integers go into a stream as 4 little-endian bytes, floats by their bits.

#define STBRP_STATIC
#define STB_RECT_PACK_IMPLEMENTATION
#include "dil/third_party/stb_rect_pack.h"

// The one change from DIL's build: stb's memory comes zeroed, with slack. stb reads memory it
// never wrote in three places -- cx1/cy1 of a TrueType vertex, the pixels of a box with no
// outline, and one vertex past its array for a one-point contour that starts off the
// curve -- and gets heap garbage there; rdil reads 0, which is what this gives stb too.
#include <stdlib.h>
#define STBTT_malloc(x, u) ((void)(u), calloc(1, (x) + 64))
#define STBTT_free(x, u) ((void)(u), free(x))

#define STBTT_STATIC
#define STB_TRUETYPE_IMPLEMENTATION
#include "dil/third_party/stb_truetype.h"

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

struct Hash
{
    uint64_t h = 1469598103934665603ull;
    uint64_t n = 0;
    void bytes(const void* p, size_t len)
    {
        const unsigned char* b = (const unsigned char*)p;
        for (size_t i = 0; i < len; ++i)
        {
            h ^= b[i];
            h *= 1099511628211ull;
        }
        n += len;
    }
    void i(int32_t v)
    {
        unsigned char b[4] = { (unsigned char)v, (unsigned char)(v >> 8), (unsigned char)(v >> 16), (unsigned char)(v >> 24) };
        bytes(b, 4);
    }
    void f(float v)
    {
        uint32_t u;
        memcpy(&u, &v, 4);
        i((int32_t)u);
    }
    std::string text(const char* tag) const
    {
        char buf[96];
        snprintf(buf, sizeof buf, "\t%s %llu:%016llx", tag, (unsigned long long)n, (unsigned long long)h);
        return buf;
    }
};

static std::vector<int> sample(int n, int most)
{
    std::vector<int> g;
    if (n <= most)
        for (int i = 0; i < n; ++i)
            g.push_back(i);
    else
        for (int i = 0; i < most; ++i)
            g.push_back((int)((long long)i * n / most));
    return g;
}

static std::string face(const unsigned char* data, int index)
{
    std::string line;
    const int off = stbtt_GetFontOffsetForIndex(data, index);
    stbtt_fontinfo info;
    if (off < 0 || !stbtt_InitFont(&info, data, off))
        return "\tinit-failed";
    Hash I, C, M, S, K, B, P, D, R;
    I.i(off);
    I.i(info.numGlyphs);
    I.i((int)info.loca); I.i((int)info.head); I.i((int)info.glyf); I.i((int)info.hhea); I.i((int)info.hmtx);
    I.i((int)info.kern); I.i((int)info.gpos); I.i((int)info.index_map); I.i(info.indexToLocFormat);
    I.i(info.cff.size);
    int a, d, g;
    stbtt_GetFontVMetrics(&info, &a, &d, &g);
    I.i(a); I.i(d); I.i(g);
    int x0, y0, x1, y1;
    stbtt_GetFontBoundingBox(&info, &x0, &y0, &x1, &y1);
    I.i(x0); I.i(y0); I.i(x1); I.i(y1);
    I.f(stbtt_ScaleForPixelHeight(&info, 16.0f));
    I.f(stbtt_ScaleForMappingEmToPixels(&info, 16.0f));
    for (int nid = 0; nid < 7; ++nid)
    {
        const int plats[3][3] = { { STBTT_PLATFORM_ID_MICROSOFT, STBTT_MS_EID_UNICODE_BMP, STBTT_MS_LANG_ENGLISH },
                                  { STBTT_PLATFORM_ID_MAC, STBTT_MAC_EID_ROMAN, STBTT_MAC_LANG_ENGLISH },
                                  { STBTT_PLATFORM_ID_MICROSOFT, 0, STBTT_MS_LANG_ENGLISH } };
        for (const auto& p : plats)
        {
            int len = 0;
            const char* s = stbtt_GetFontNameString(&info, &len, p[0], p[1], p[2], nid);
            I.i(s ? len : -1);
            if (s)
                I.bytes(s, (size_t)len);
        }
    }
    line += I.text("I");

    for (int cp = 0; cp < 0x3000; ++cp)
        C.i(stbtt_FindGlyphIndex(&info, cp));
    for (int cp = 0x3000; cp <= 0x10FFFF; cp += 97)
        C.i(stbtt_FindGlyphIndex(&info, cp));
    line += C.text("C");

    const std::vector<int> glyphs = sample(info.numGlyphs, 300);
    for (int gi : glyphs)
    {
        int adv, lsb;
        stbtt_GetGlyphHMetrics(&info, gi, &adv, &lsb);
        M.i(adv); M.i(lsb);
        int bx0 = 0, by0 = 0, bx1 = 0, by1 = 0;
        M.i(stbtt_GetGlyphBox(&info, gi, &bx0, &by0, &bx1, &by1));
        M.i(bx0); M.i(by0); M.i(bx1); M.i(by1);
        M.i(stbtt_IsGlyphEmpty(&info, gi));

        stbtt_vertex* v = nullptr;
        const int nv = stbtt_GetGlyphShape(&info, gi, &v);
        S.i(nv);
        for (int k = 0; k < nv; ++k)
        {
            S.i(v[k].x); S.i(v[k].y); S.i(v[k].cx); S.i(v[k].cy); S.i(v[k].cx1); S.i(v[k].cy1); S.i(v[k].type);
        }
        if (getenv("FONT_DUMP_DETAIL"))
        {
            fprintf(stderr, "S %d %d", gi, nv);
            for (int q = 0; q < nv; ++q)
                fprintf(stderr, " %d:%d,%d,%d,%d", v[q].type, v[q].x, v[q].y, v[q].cx, v[q].cy);
            fprintf(stderr, "\n");
        }
        stbtt_FreeShape(&info, v);
    }
    line += M.text("M") + S.text("S");

    const std::vector<int> kg = sample(info.numGlyphs, 60);
    for (int g1 : kg)
        for (int g2 : kg)
        {
            K.i(stbtt_GetGlyphKernAdvance(&info, g1, g2));
            K.i(stbtt__GetGlyphKernInfoAdvance(&info, g1, g2));
            K.i(stbtt__GetGlyphGPOSInfoAdvance(&info, g1, g2));
        }
    for (int c1 = 'A'; c1 <= 'z'; ++c1)
        for (int c2 = 'A'; c2 <= 'z'; ++c2)
            K.i(stbtt_GetGlyphKernAdvance(&info, stbtt_FindGlyphIndex(&info, c1), stbtt_FindGlyphIndex(&info, c2)));
    line += K.text("K");

    const float sizes[4] = { 11.0f, 14.5f, 20.0f, 33.0f };
    stbrp_context rp;
    std::vector<stbrp_node> nodes(1024);
    stbrp_init_target(&rp, 1024, 1024, nodes.data(), (int)nodes.size());
    for (float px : sizes)
    {
        const float scale = stbtt_ScaleForMappingEmToPixels(&info, px);
        for (int gi : glyphs)
        {
            int bx0, by0, bx1, by1;
            stbtt_GetGlyphBitmapBoxSubpixel(&info, gi, scale * 2, scale, 0.0f, 0.0f, &bx0, &by0, &bx1, &by1);
            B.i(bx0); B.i(by0); B.i(bx1); B.i(by1);
            const int w = bx1 - bx0 + 1, h = by1 - by0;
            if (w <= 1 || h <= 0 || w > 4096 || h > 4096)
                continue;
            std::vector<unsigned char> px_(w * h, 0);
            float sx = 0, sy = 0;
            stbtt_MakeGlyphBitmapSubpixelPrefilter(&info, px_.data(), w, h, w, scale * 2, scale, 0.0f, 0.0f, 2, 1, &sx, &sy, gi);
            B.f(sx); B.f(sy);
            B.bytes(px_.data(), px_.size());

            stbrp_rect r = {};
            r.id = gi;
            r.w = w + 1;
            r.h = h + 1;
            R.i(stbrp_pack_rects(&rp, &r, 1));
            R.i(r.x); R.i(r.y); R.i(r.was_packed);
            if (!r.was_packed)
                stbrp_init_target(&rp, 1024, 1024, nodes.data(), (int)nodes.size());
        }
    }
    line += B.text("B") + R.text("R");

    const float ps = stbtt_ScaleForMappingEmToPixels(&info, 17.0f);
    for (int gi : glyphs)
    {
        int w = 0, h = 0, xo = 0, yo = 0;
        unsigned char* bm = stbtt_GetGlyphBitmapSubpixel(&info, ps, ps, 0.3f, 0.6f, gi, &w, &h, &xo, &yo);
        P.i(w); P.i(h); P.i(xo); P.i(yo);
        P.i(bm ? 1 : 0);
        if (bm)
            P.bytes(bm, (size_t)w * h);
        if (getenv("FONT_DUMP_DETAIL"))
        {
            Hash one;
            if (bm)
                one.bytes(bm, (size_t)w * h);
            fprintf(stderr, "P %d %d %d %d %d %s\n", gi, w, h, xo, yo, one.text("").c_str() + 1);
        }
        stbtt_FreeBitmap(bm, nullptr);
    }
    line += P.text("P");

    const float ss = stbtt_ScaleForPixelHeight(&info, 48.0f);
    for (int gi : sample(info.numGlyphs, 24))
    {
        int w = 0, h = 0, xo = 0, yo = 0;
        unsigned char* sdf = stbtt_GetGlyphSDF(&info, ss, gi, 6, 128, 128.0f / 6.0f, &w, &h, &xo, &yo);
        D.i(sdf ? 1 : 0);
        if (sdf)
        {
            D.i(w); D.i(h); D.i(xo); D.i(yo);
            D.bytes(sdf, (size_t)w * h);
        }
        stbtt_FreeSDF(sdf, nullptr);
    }
    line += D.text("D");
    return line;
}

int main()
{
    std::string path;
    while (std::getline(std::cin, path))
    {
        if (!path.empty() && path.back() == '\r')
            path.pop_back();
        if (path.size() >= 3 && (unsigned char)path[0] == 0xEF && (unsigned char)path[1] == 0xBB && (unsigned char)path[2] == 0xBF)
            path = path.substr(3);
        if (path.empty())
            continue;
        std::ifstream f(path, std::ios::binary);
        if (!f)
        {
            printf("%s\tunreadable\n", path.c_str());
            continue;
        }
        std::ostringstream ss;
        ss << f.rdbuf();
        const std::string bytes = ss.str();
        const unsigned char* data = (const unsigned char*)bytes.data();
        int n = stbtt_GetNumberOfFonts(data);
        std::string line = path + "\tfonts " + std::to_string(n);
        if (n > 4)
            n = 4;
        for (int i = 0; i < n; ++i)
            line += "\n" + path + "#" + std::to_string(i) + face(data, i);
        line += "\n";
        fwrite(line.data(), 1, line.size(), stdout);
        fflush(stdout);
    }
    return 0;
}
