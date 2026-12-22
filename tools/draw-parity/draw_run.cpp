// DIL's side of rdil-render's draw-list parity check (run.ps1): runs each script named on
// stdin through DIL's DrawList (dil/render/dil_draw.cpp) and prints one line a script:
//   <path> V <n>:<fnv> I <n>:<fnv> C <n>:<fnv> P <n>:<fnv> R <n>:<fnv>
// -- the vertices, indices, commands, passes (+ variant params) at every `dump` and at the
// end, and R every value an op returned. The Rust twin is
// crates/rdil-render/examples/draw_run.rs; the scripts come from gen.py. One op a line:
// a name, then numbers (see gen.py for each op's arguments).

#include "dil/render/dil_box_shadow.h"
#include "dil/render/dil_color_matrix.h"
#include "dil/render/dil_draw.h"
#include "dil/render/dil_font.h"
#include "dil/render/dil_font_detail.h"
#include "dil/render/dil_gpu.h"
#include "dil/render/dil_gradient.h"
#include "dil/render/dil_path.h"

#include <map>

#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>

using namespace dil;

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
    bool trace = false;   // DRAW_DETAIL: R's values as they go in
    void u32(uint32_t v)
    {
        if (trace)
            fprintf(stderr, "r %08x\n", v);
        unsigned char b[4] = { (unsigned char)v, (unsigned char)(v >> 8), (unsigned char)(v >> 16), (unsigned char)(v >> 24) };
        bytes(b, 4);
    }
    void i(int32_t v) { u32((uint32_t)v); }
    void u64(uint64_t v) { u32((uint32_t)v); u32((uint32_t)(v >> 32)); }
    // A NaN as one NaN: its sign and payload are unspecified (LLVM folds (-x) * c into
    // x * -c, MSVC negates x), and no NaN reaches a pixel -- a vertex that is one drops its
    // primitive.
    void f(float v) { uint32_t u; memcpy(&u, &v, 4); u32(v != v ? 0x7FC00000u : u); }
    void rect(const ClipRect& r) { f(r.x0); f(r.y0); f(r.x1); f(r.y1); }
    std::string text(const char* tag) const
    {
        char b[96];
        snprintf(b, sizeof b, " %s %llu:%016llx", tag, (unsigned long long)n, (unsigned long long)h);
        return b;
    }
};

#ifndef DRAW_RUN_GL
// A null GPU, as rdil-render's: textures kept as pixels, numbered from 1, a version noted
// on every create and update (dil_gl.cpp's note_texture calls). What dil_gradient.cpp and
// the font atlas reach.
namespace dil {
namespace gpu {
struct NullTex
{
    int                  w = 0, h = 0;
    Format               fmt = Format::R8;
    std::vector<uint8_t> px;
};
static std::map<TextureId, NullTex> g_null;
static TextureId                    g_null_next = 1;
int  generation() { return 1; }
bool ready() { return true; }
TextureId create_texture(int w, int h, Format fmt, const void* pixels)
{
    if (w <= 0 || h <= 0)
        return 0;
    NullTex t;
    t.w = w;
    t.h = h;
    t.fmt = fmt;
    const size_t n = (size_t)w * (size_t)h * (fmt == Format::R8 ? 1 : 4);
    t.px.assign(n, 0);
    if (pixels)
        memcpy(t.px.data(), pixels, n);
    const TextureId id = g_null_next++;
    g_null[id] = t;
    note_texture(id);
    return id;
}
void update_texture(TextureId tex, int x, int y, int w, int h, Format fmt, const void* pixels)
{
    auto it = g_null.find(tex);
    if (it == g_null.end())
        return;
    NullTex& t = it->second;
    if (t.fmt != fmt || x < 0 || y < 0 || w <= 0 || h <= 0 || x + w > t.w || y + h > t.h)
        return;
    const size_t bpp = fmt == Format::R8 ? 1 : 4;
    for (int row = 0; row < h; ++row)
        memcpy(t.px.data() + ((size_t)(y + row) * t.w + x) * bpp, (const uint8_t*)pixels + (size_t)row * w * bpp, (size_t)w * bpp);
    note_texture(tex);
}
void destroy_texture(TextureId tex) { g_null.erase(tex); }
} // namespace gpu
} // namespace dil
#else
// The GL mode (run.ps1 -Gl): DIL's own dil_gl.cpp, on a context made as DIL's picture
// checks make theirs (dil_test_grab.cpp over dil_desktop_win32.cpp's create_gl()): a
// window never shown, 32-bit RGBA with 8 bits of alpha, wglCreateContext.
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#define NOMINMAX
#include <windows.h>
namespace dil {
void log_error(const char* tag, const char* fmt, ...)
{
    va_list ap;
    va_start(ap, fmt);
    fprintf(stderr, "%s: ", tag);
    vfprintf(stderr, fmt, ap);
    fprintf(stderr, "\n");
    va_end(ap);
}
} // namespace dil
#ifdef DRAW_RUN_VK
// The Vulkan mode (run.ps1 -Vulkan): DIL's own dil_vulkan.cpp, headless (render_to_rgba),
// through dil_gpu.cpp's dispatch. Its backend is Linux's: vk_setup.py's dlfcn.h is the
// Linux it needs here. OpenGL is not linked, so the dispatch's other arm is empty.
namespace dil {
void log_warning(const char* tag, const char* fmt, ...);
void log_info(const char*, const char*, ...) {}
void graphics_lost()
{
    gpu::lost();
    font::graphics_lost();
}
namespace gpu {
namespace gl {
bool init() { return false; }
void shutdown() {}
void lost() {}
int  generation() { return 1; }
bool ready() { return false; }
TextureId create_texture(int, int, Format, const void*) { return 0; }
void      update_texture(TextureId, int, int, int, int, Format, const void*) {}
void      destroy_texture(TextureId) {}
bool      make_mipmapped(TextureId) { return false; }
void      render(const DrawList&, int, int) {}
bool      render_to_rgba(const DrawList&, int, int, std::vector<uint8_t>&) { return false; }
const FrameStats& last_stats() { static FrameStats s; return s; }
} // namespace gl
// (what a Linux host's GL path and frame hook are to the dispatch)
bool gl_begin(int, int, float, float, float, float) { return false; }
bool gl_begin_partial(int, int, float, float, float, float, int, int, int, int) { return false; }
bool gl_read_rgb(int, int, int, int, int, std::vector<uint8_t>&) { return false; }
void set_gl_loader(void* (*)(const char*)) {}
} // namespace gpu
void run_gpu_frame_begin_hook() {}
} // namespace dil
static bool make_gl_context()
{
    gpu::select(gpu::Api::Vulkan);
    return true;
}
#elif defined(DRAW_RUN_D3D)
// The Direct3D mode (run.ps1 -D3d): DIL's own dil_d3d11.cpp (through dil_gpu.cpp's
// dispatch, Direct3D the only backend) on the software rasteriser -- the same pixels on
// any machine -- with hidden windows for the swap chains.
#include "dil/render/dil_d3d11.h"
#include "g_shaders.h"
namespace dil {
void log_info(const char*, const char*, ...) {}
void graphics_lost()
{
    gpu::lost();
    font::graphics_lost();
}
} // namespace dil
extern const char* const kShaderText[4];
static gpu::d3d11::WindowTarget* g_win = nullptr;
static gpu::d3d11::WindowTarget* g_win2 = nullptr;
static gpu::d3d11::WindowTarget* g_win3 = nullptr;
static HWND hidden_window(int w, int h, bool see_through)
{
    WNDCLASSEXW wc = { sizeof(wc), 0, &DefWindowProcW, 0, 0, GetModuleHandleW(nullptr), nullptr, nullptr, nullptr, nullptr, L"DrawRunD3d", nullptr };
    RegisterClassExW(&wc);
    return CreateWindowExW(see_through ? WS_EX_NOREDIRECTIONBITMAP : 0, L"DrawRunD3d", L"", WS_POPUP, 0, 0, w, h, nullptr, nullptr,
                           wc.hInstance, nullptr);
}
static bool make_gl_context()
{
    gpu::select(gpu::Api::D3D11);
    gpu::d3d11::register_shader(kShaderText[0], k_g0, (unsigned)sizeof k_g0);
    gpu::d3d11::register_shader(kShaderText[1], k_g1, (unsigned)sizeof k_g1);
    gpu::d3d11::register_shader(kShaderText[2], k_g2, (unsigned)sizeof k_g2);
    gpu::d3d11::register_shader(kShaderText[3], k_g3, (unsigned)sizeof k_g3);
    gpu::d3d11::DeviceInfo info;
    g_win = gpu::d3d11::create_main(hidden_window(640, 480, false), true, false, info);
    if (!g_win)
        return false;
    g_win2 = gpu::d3d11::create_secondary(hidden_window(200, 150, false), false);
    g_win3 = gpu::d3d11::create_secondary(hidden_window(200, 150, true), true);
    return true;
}
// One frame into a window: begun, drawn, read back, shown.
static void window_frame(Hash& G, gpu::d3d11::WindowTarget* t, const DrawList& dl, int w, int h, bool keep, const ClipRect* dirty)
{
    namespace d = gpu::d3d11;
    std::vector<uint8_t> rgb;
    G.i(t != nullptr);
    if (!t)
        return;
    G.i(d::buffer_age(t));
    G.i(d::begin(t, w, h, 0.1f, 0.2f, 0.3f, keep));
    gpu::render(dl, w, h);
    G.i(d::read(t, 0, 0, w, h, rgb));
    G.bytes(rgb.data(), rgb.size());
    G.i(d::read(t, 10, 20, w - 30, h - 40, rgb));
    G.bytes(rgb.data(), rgb.size());
    G.i(d::present(t, dirty));
}
#else
static bool make_gl_context()
{
    WNDCLASSEXW wc = { sizeof(wc), 0, &DefWindowProcW, 0, 0, GetModuleHandleW(nullptr), nullptr, nullptr, nullptr, nullptr, L"DrawRunGl", nullptr };
    RegisterClassExW(&wc);
    HWND hwnd = CreateWindowW(L"DrawRunGl", L"", WS_POPUP, 0, 0, 64, 64, nullptr, nullptr, wc.hInstance, nullptr);
    if (!hwnd)
        return false;
    HDC dc = GetDC(hwnd);
    PIXELFORMATDESCRIPTOR pfd = {};
    pfd.nSize      = sizeof(pfd);
    pfd.nVersion   = 1;
    pfd.dwFlags    = PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER;
    pfd.iPixelType = PFD_TYPE_RGBA;
    pfd.cColorBits = 32;
    pfd.cAlphaBits = 8;
    const int pf = ChoosePixelFormat(dc, &pfd);
    if (pf == 0 || !SetPixelFormat(dc, pf, &pfd))
        return false;
    HGLRC rc = wglCreateContext(dc);
    return rc && wglMakeCurrent(dc, rc) != FALSE;
}
#endif
#endif

// The scripts' ShaderEffect sources: g0..g2 fragment stages, g3 a vertex stage.
extern const char* const kShaderText[4] = {
    "void main() { fColor = texture(source, dil_TexCoord0).bgra; }",
    "void main() { lowp vec4 c = texture(source, dil_TexCoord0); fColor = vec4(c.rgb * (0.5 + u0 * 0.01), c.a) * dil_Opacity; }",
    "void main() { fColor = texture(source, dil_TexCoord0 + vec2(u1, u2) * 0.001) * 0.75 + texture(uTex1, dil_TexCoord0) * 0.25; }",
    "void main() { dil_TexCoord0 = dil_MultiTexCoord0; gl_Position = dil_Matrix * (dil_Vertex + vec4(u3, 0.0, 0.0, 0.0)); }",
};

// An item's key as DIL takes it: an address, here the number itself.
static const void* key_ptr(uint64_t k) { return k ? (const void*)(uintptr_t)k : nullptr; }
static uint64_t ptr_key(const void* p) { return (uint64_t)(uintptr_t)p; }

// The grid a projection draws a layer back through, the same in both harnesses: 3 x 3
// cells, each corner placed by the map.
static void grid3(DrawList& dl, const Mat3& m, ClipRect b, uint32_t tint)
{
    const int n = 3;
    const DrawIdx base = dl.vtx_index();
    for (int j = 0; j <= n; ++j)
        for (int i = 0; i <= n; ++i)
        {
            const float u = (float)i / (float)n, v = (float)j / (float)n;
            dl.prim_vtx(m.map(Vec2(b.x0 + (b.x1 - b.x0) * u, b.y0 + (b.y1 - b.y0) * v)), Vec2(u, v), tint);
        }
    for (int j = 0; j < n; ++j)
        for (int i = 0; i < n; ++i)
        {
            const DrawIdx a = base + (DrawIdx)(j * (n + 1) + i);
            dl.prim_idx(a); dl.prim_idx(a + 1); dl.prim_idx(a + n + 2);
            dl.prim_idx(a); dl.prim_idx(a + n + 2); dl.prim_idx(a + n + 1);
        }
}

// dil_font_dwrite.cpp's one call into the runtime.
namespace dil {
void log_warning(const char*, const char*, ...) {}
} // namespace dil

// What a script's resolver and fallback loader answer from (f_pool).
static std::vector<font::Face*> g_pool;
static font::Face* test_resolver(const char* family, int weight, bool italic)
{
    if (g_pool.empty() || (italic && weight > 600))
        return nullptr;
    return g_pool[(strlen(family) + (size_t)(weight / 100)) % g_pool.size()];
}
static font::Face* test_fallback(char32_t cp)
{
    if (g_pool.empty() || (cp & 3) == 0)
        return nullptr;
    return g_pool[cp % g_pool.size()];
}

struct Run
{
    DrawList                   dl;
    std::vector<int>           layers;
    std::vector<RecordMark>    marks;
    std::vector<DrawRecording> recs = std::vector<DrawRecording>(8);
    std::vector<DrawList::ReplaySpan> spans = std::vector<DrawList::ReplaySpan>(8);
    DamageTracker              dt;
    std::vector<GradientStop>  stops;
    Path                       path;
    GradientSpec               gspec;
    std::vector<GradientStop>  gstops;
    DrawIdx                    gmark = 0;
    bool                       gopen = false;
    Hash V, I, C, P, R;

    std::istringstream* in = nullptr;
    // numbers by strtof / strtoll: correctly rounded, as Rust's parse is
    float f() { std::string s; *in >> s; return s.empty() ? 0.0f : strtof(s.c_str(), nullptr); }
    int64_t n() { std::string s; *in >> s; return s.empty() ? 0 : strtoll(s.c_str(), nullptr, 10); }
    Vec2 v2() { const float x = f(); return Vec2(x, f()); }
    ClipRect rect() { ClipRect r; r.x0 = f(); r.y0 = f(); r.x1 = f(); r.y1 = f(); return r; }
    Corners corners() { Corners c; c.tl = f(); c.tr = f(); c.br = f(); c.bl = f(); return c; }
    Mat2D mat() { Mat2D m; m.a = f(); m.b = f(); m.c = f(); m.d = f(); m.tx = f(); m.ty = f(); return m; }
    VariantParams vp() { VariantParams p; for (float& x : p.p) x = f(); return p; }
    Gradient gradient()
    {
        stops.clear();
        const int k = (int)n();
        for (int i = 0; i < k; ++i)
        {
            GradientStop s;
            s.at  = f();
            s.col = (uint32_t)n();
            stops.push_back(s);
        }
        Gradient g;
        g.stops = stops.data();
        g.count = (int)stops.size();
        return g;
    }
    std::vector<Vec2> pts()
    {
        const int k = (int)n();
        std::vector<Vec2> p;
        for (int i = 0; i < k; ++i)
            p.push_back(v2());
        return p;
    }

    void dump()
    {
        if (getenv("DRAW_DETAIL"))
        {
            for (const DrawVert& v : dl.vertices())
                fprintf(stderr, "v %.9g %.9g %.9g %.9g %08x\n", v.pos.x, v.pos.y, v.uv.x, v.uv.y, v.col);
            for (const DrawPass& p : dl.passes())
                fprintf(stderr, "p %.9g %.9g %.9g %.9g d%d s%d %d %d bb %.9g %.9g %.9g %.9g\n", p.box.x0, p.box.y0, p.box.x1,
                        p.box.y1, p.depth, p.scratch, p.tex_w, p.tex_h, p.back_box.x0, p.back_box.y0, p.back_box.x1, p.back_box.y1);
            for (const DrawPass& p : dl.passes())
                fprintf(stderr, "q %d %llu %d\n", (int)p.mipmap, (unsigned long long)ptr_key(p.id), (int)p.stencil);
            fprintf(stderr, "z %d %d %.9g %.9g %.9g %.9g %.9g %d\n", (int)dl.customs().size(), dl.shader_count(), dl.clip().x0,
                    dl.clip().y0, dl.clip().x1, dl.clip().y1, dl.opacity(), (int)dl.transform_flat());
            for (const VariantParams& q : dl.variant_params())
            {
                fprintf(stderr, "vp");
                for (float x : q.p)
                    fprintf(stderr, " %.9g", x);
                fprintf(stderr, "\n");
            }
        }
        for (const DrawVert& v : dl.vertices())
        {
            V.f(v.pos.x); V.f(v.pos.y); V.f(v.uv.x); V.f(v.uv.y); V.u32(v.col);
        }
        for (DrawIdx i : dl.indices())
            I.u32(i);
        for (const DrawCmd& c : dl.commands())
        {
            C.rect(c.clip); C.u32(c.tex); C.u32(c.idx_offset); C.u32(c.elem_count); C.i(c.pass); C.i(c.tex_pass);
            C.i((int)c.effect.kind); C.f(c.effect.radius); C.f(c.effect.offset_x); C.f(c.effect.offset_y);
            C.u32(c.effect.color); C.f(c.effect.amount); C.i(c.effect.program); C.i(c.effect.custom);
            C.i((int)c.variant); C.i(c.vparams); C.i((int)c.sampler); C.i((int)c.blend); C.u64(ptr_key(c.tex1));
            C.i((int)c.stencil);
        }
        for (const DrawPass& p : dl.passes())
        {
            P.rect(p.box); P.i(p.depth); P.i(p.scratch); P.i(p.tex_w); P.i(p.tex_h); P.rect(p.back_box);
            P.i(p.mipmap); P.u64(ptr_key(p.id)); P.i(p.stencil);
        }
        for (const VariantParams& q : dl.variant_params())
            for (float x : q.p)
                P.f(x);
        P.i((int)dl.customs().size());
        P.i(dl.shader_count());
        P.rect(dl.clip());
        P.f(dl.opacity());
        P.i(dl.transform_flat());
    }

#include "font_ops.inc"

    void op(const std::string& name)
    {
        if (name == "begin") dl.begin(rect());
        else if (name == "shared")
        {
            DrawShared& s = draw_shared();
            s.fringe = f(); s.white_uv = v2(); s.white_tex = (TextureId)n(); s.circle_max_error = f();
            s.screen_rows_up = n() != 0;
        }
        else if (name == "push_clip") { const ClipRect r = rect(); dl.push_clip(r, n() != 0); }
        else if (name == "pop_clip") dl.pop_clip();
        else if (name == "push_xf") dl.push_transform(mat());
        else if (name == "push_rot") dl.push_transform(Mat2D::rotation(f()));
        else if (name == "push_around") { const Vec2 o = v2(); dl.push_transform(Mat2D::around(o, Mat2D::rotation(f()))); }
        else if (name == "pop_xf") dl.pop_transform();
        else if (name == "push_op") dl.push_opacity(f());
        else if (name == "pop_op") dl.pop_opacity();
        else if (name == "push_tex") dl.push_texture((TextureId)n());
        else if (name == "pop_tex") dl.pop_texture();
        else if (name == "sampler") dl.set_sampler((Sampler)n());
        else if (name == "stencil") dl.set_stencil((StencilMode)n());
        else if (name == "need_stencil") dl.need_stencil((int)n());
        else if (name == "variant") { const Variant v = (Variant)n(); const VariantParams p = vp(); dl.set_variant(v, &p); }
        else if (name == "variant_none") dl.set_variant(Variant::None);
        else if (name == "rect_filled")
        {
            const Vec2 a = v2(), b = v2();
            const uint32_t col = (uint32_t)n();
            const Corners r = corners();
            DrawList::Flush fl;
            fl.x = (int8_t)n();
            fl.y = (int8_t)n();
            dl.add_rect_filled(a, b, col, r, fl);
        }
        else if (name == "rect_grad")
        {
            const Vec2 a = v2(), b = v2(), ga = v2(), gb = v2();
            const Corners r = corners();
            const float angle = f();
            Gradient g = gradient();
            g.angle = angle;
            dl.add_rect_gradient(a, b, g, r, ga, gb);
        }
        else if (name == "rect_bordered")
        {
            const Vec2 a = v2(), b = v2();
            const Corners r = corners();
            const float bw = f();
            const uint32_t fill = (uint32_t)n(), col = (uint32_t)n();
            R.i(dl.add_rect_bordered(a, b, r, bw, fill, col));
        }
        else if (name == "rect")
        {
            const Vec2 a = v2(), b = v2();
            const uint32_t col = (uint32_t)n();
            const Corners r = corners();
            dl.add_rect(a, b, col, r, f());
        }
        else if (name == "line") { const Vec2 a = v2(), b = v2(); const uint32_t col = (uint32_t)n(); dl.add_line(a, b, col, f()); }
        else if (name == "circle") { const Vec2 c = v2(); const float r = f(); const uint32_t col = (uint32_t)n(); dl.add_circle_filled(c, r, col, (int)n()); }
        else if (name == "tri") { const Vec2 a = v2(), b = v2(), c = v2(); dl.add_triangle_filled(a, b, c, (uint32_t)n()); }
        else if (name == "poly") { const uint32_t col = (uint32_t)n(); const std::vector<Vec2> p = pts(); dl.add_convex_poly_filled(p.data(), (int)p.size(), col); }
        else if (name == "poly_grad")
        {
            const Vec2 from = v2(), to = v2();
            const Gradient g = gradient();
            const std::vector<Vec2> p = pts();
            dl.add_convex_poly_gradient(p.data(), (int)p.size(), g, from, to);
        }
        else if (name == "polyline")
        {
            const uint32_t col = (uint32_t)n();
            const bool closed = n() != 0;
            const float th = f();
            const std::vector<Vec2> p = pts();
            dl.add_polyline(p.data(), (int)p.size(), col, closed, th);
        }
        else if (name == "image")
        {
            const TextureId t = (TextureId)n();
            const Vec2 a = v2(), b = v2(), u0 = v2(), u1 = v2();
            dl.add_image(t, a, b, u0, u1, (uint32_t)n());
        }
        else if (name == "image_quad")
        {
            const TextureId t = (TextureId)n();
            Vec2 p[4], uv[4];
            for (Vec2& q : p) q = v2();
            for (Vec2& q : uv) q = v2();
            dl.add_image_quad(t, p, uv, (uint32_t)n());
        }
        else if (name == "path_line") dl.path_line_to(v2());
        else if (name == "path_arc") { const Vec2 c = v2(); const float r = f(), a0 = f(), a1 = f(); dl.path_arc_to(c, r, a0, a1, (int)n()); }
        else if (name == "path_rect") { const Vec2 a = v2(), b = v2(); dl.path_rect(a, b, corners()); }
        else if (name == "path_quad") { const Vec2 c = v2(), p = v2(); dl.path_bezier_quadratic_to(c, p, (int)n()); }
        else if (name == "path_cubic") { const Vec2 c0 = v2(), c1 = v2(), p = v2(); dl.path_bezier_cubic_to(c0, c1, p, (int)n()); }
        else if (name == "path_fill") dl.path_fill_convex((uint32_t)n());
        else if (name == "path_stroke") { const uint32_t col = (uint32_t)n(); const bool closed = n() != 0; dl.path_stroke(col, closed, f()); }
        else if (name == "path_clear") dl.path_clear();
        else if (name == "prim_begin") dl.prim_begin();
        else if (name == "prim_end") dl.prim_end();
        else if (name == "prim_vtx") { const Vec2 p = v2(), uv = v2(); dl.prim_vtx(p, uv, (uint32_t)n()); }
        else if (name == "prim_vtx_pm") { const Vec2 p = v2(), uv = v2(); dl.prim_vtx_pm(p, uv, (uint32_t)n()); }
        else if (name == "prim_idx") dl.prim_idx((DrawIdx)n());
        else if (name == "remap_uv") { const DrawIdx from = (DrawIdx)n(); dl.remap_uv(from, mat()); }
        else if (name == "begin_layer")
        {
            const ClipRect b = rect();
            const int tw = (int)n(), th = (int)n();
            const bool mip = n() != 0, det = n() != 0;
            const uint64_t key = (uint64_t)n();
            const int id = dl.begin_layer(b, tw, th, mip, det, key_ptr(key));
            layers.push_back(id);
            R.i(id);
        }
        else if (name == "end_layer")
        {
            EffectParams fx;
            fx.kind = (EffectKind)n(); fx.radius = f(); fx.offset_x = f(); fx.offset_y = f(); fx.color = (uint32_t)n();
            fx.amount = f(); fx.program = (int)n(); fx.custom = (int16_t)n();
            const float alpha = f();
            const bool has_own = n() != 0;
            const Mat2D own = mat();
            const bool has_back = n() != 0;
            LayerBack back;
            back.sampler = (Sampler)n(); back.hide = n() != 0; back.round_clip = n() != 0; back.clip = rect();
            back.radii = corners(); back.blend = (BlendMode)n(); back.variant = (Variant)n(); back.vp = vp();
            back.tex1 = key_ptr((uint64_t)n()); back.map_frame = n() != 0;
            const bool has_proj = n() != 0;
            Mat3 proj;
            for (float& x : proj.m) x = f();
            back.uv_offset = n() != 0;
            back.over = rect();
            if (has_proj)
            {
                back.proj = &proj;
                back.grid = grid3;
            }
            // which layer: the innermost open one, or one named (`pass` < 0: the top)
            const int pass = (int)n();
            int p = pass;
            if (p < 0)
            {
                p = layers.empty() ? 0 : layers.back();
                if (!layers.empty())
                    layers.pop_back();
            }
            dl.end_layer(p, fx, alpha, has_own ? &own : nullptr, has_back ? &back : nullptr);
        }
        else if (name == "push_blend") dl.push_blend((BlendMode)n());
        else if (name == "pop_blend") dl.pop_blend();
        else if (name == "add_shader")
        {
            // g0..g2 are real ShaderEffect fragment sources, g3 a vertex stage; anything
            // else is its own name, which no compiler takes
            std::string s;
            *in >> s;
            for (int k = 0; k < 4; ++k)
                if (s == std::string("g") + (char)('0' + k))
                    s = kShaderText[k];
            R.i(dl.add_shader(s.c_str()));
        }
        else if (name == "add_custom")
        {
            CustomEffect c;
            for (float& x : c.u) x = f();
            for (TextureId& t : c.tex) t = (TextureId)n();
            for (const void*& k : c.key) k = key_ptr((uint64_t)n());
            c.vertex = (int)n(); c.mesh_w = (int)n(); c.mesh_h = (int)n(); c.dp = f();
            R.i(dl.add_custom(c));
            std::vector<float> mesh;
            effect_mesh(c, 37, 23, mesh);
            for (float x : mesh)
                R.f(x);
        }
        else if (name == "tag_pass") { const uint64_t k = (uint64_t)n(); dl.tag_pass(key_ptr(k), (int)n()); R.i(dl.pass_of(key_ptr(k))); }
        else if (name == "record_begin") marks.push_back(dl.record_begin());
        else if (name == "record_end")
        {
            const int slot = (int)n();
            const Vec2 o = v2();
            if (marks.empty())
                return;
            const RecordMark m = marks.back();
            marks.pop_back();
            R.i(dl.record_end(m, o, recs[(size_t)slot]));
            const DrawRecording& r = recs[(size_t)slot];
            for (const DrawVert& v : r.vtx) { R.f(v.pos.x); R.f(v.pos.y); R.f(v.uv.x); R.f(v.uv.y); R.u32(v.col); }
            for (DrawIdx i : r.idx) R.u32(i);
            for (const DrawRecording::Run& q : r.runs)
            {
                R.rect(q.clip); R.i(q.own_clip); R.u32(q.tex); R.u32(q.count); R.i((int)q.sampler); R.i((int)q.blend);
                R.i((int)q.variant); R.i(q.vp);
            }
            R.i((int)r.vps.size());
        }
        else if (name == "record_drop")
        {
            if (marks.empty())
                return;
            const RecordMark m = marks.back();
            marks.pop_back();
            dl.record_drop(m);
        }
        else if (name == "replay") { const int slot = (int)n(); dl.replay(recs[(size_t)slot], v2()); }
        else if (name == "replay_fixed") { const int slot = (int)n(); spans[(size_t)slot] = dl.replay_fixed(recs[(size_t)slot], v2()); }
        else if (name == "move_replayed") { const int slot = (int)n(); dl.move_replayed(recs[(size_t)slot], spans[(size_t)slot], v2()); }
        else if (name == "note_texture") note_texture((TextureId)n());
        else if (name == "quiet") quiet_texture_notes(n() != 0);
        else if (name == "damage")
        {
            const int w = (int)n(), h = (int)n();
            const uint32_t clear = (uint32_t)n();
            bool full = false;
            R.rect(dt.frame(dl, w, h, clear, full));
            R.i(full);
        }
        else if (name == "damage_known") { bool full = false; R.rect(dt.known(rect(), full)); R.i(full); }
        else if (name == "damage_age") { bool full = false; R.rect(dt.for_age((int)n(), full)); R.i(full); }
        else if (name == "not_shown") dt.not_shown();
        else if (name == "damage_reset") dt.reset();
        else if (name == "solid_at") { const Vec2 p = v2(); R.u32(solid_color_at(dl, p, (uint32_t)n())); }
        else if (name == "keys")
        {
            const std::vector<DrawPass>& passes = dl.passes();
            std::vector<std::vector<int>> of_pass(passes.size());
            std::vector<int> back_by(passes.size(), -1);
            for (size_t ci = 0; ci < dl.commands().size(); ++ci)
            {
                const DrawCmd& c = dl.commands()[ci];
                if (c.pass >= 0 && (size_t)c.pass < passes.size())
                    of_pass[(size_t)c.pass].push_back((int)ci);
                if (c.tex_pass > 0 && (size_t)c.tex_pass < passes.size())
                    back_by[(size_t)c.tex_pass] = (int)ci;
            }
            std::vector<uint64_t> key;
            layer_keys(dl, of_pass, back_by, key);
            for (uint64_t k : key)
                R.u64(k);
            std::vector<int> levels;
            pass_levels(passes, levels);
            for (int l : levels)
                R.i(l);
        }
        else if (name == "misc")
        {
            // the free functions, on the numbers given
            const float w = f(), h = f();
            const Corners c = fit_corners(w, h, corners());
            R.f(c.tl); R.f(c.tr); R.f(c.br); R.f(c.bl);
            const Vec2 p0 = v2(), p1 = v2(), p3 = v2();
            BackdropRegion br;
            const bool ok = backdrop_region(p0, p1, p3, 0, 0, 300, 200, 320, 240, br);
            R.i(ok); R.i(br.x); R.i(br.y); R.i(br.w); R.i(br.h);
            for (int flip = 0; flip < 2; ++flip)
            {
                VariantParams q;
                backdrop_params(BlendMode::Overlay, p0, p1, p3, br, 64, 48, flip != 0, q);
                for (float x : q.p) R.f(x);
            }
            const float deg = f();
            const Mat2D m = Mat2D::rotation(deg) * Mat2D::scaling(w * 0.01f + 0.5f, h * 0.01f + 0.5f);
            Mat2D inv;
            R.i(invert(m, inv));
            R.f(inv.a); R.f(inv.b); R.f(inv.c); R.f(inv.d); R.f(inv.tx); R.f(inv.ty);
            R.f(m.length_scale());
            R.i(m.keeps_rects());
        }
        // ---- paths (dil_path.cpp) ----
        else if (name == "p_clear") path.clear();
        else if (name == "p_tol") path.set_tolerance(f());
        else if (name == "p_touching") path.set_touching(n() != 0);
        else if (name == "p_move") path.move_to(v2());
        else if (name == "p_line") path.line_to(v2());
        else if (name == "p_quad") { const Vec2 c = v2(); path.quad_to(c, v2()); }
        else if (name == "p_cubic") { const Vec2 c0 = v2(), c1 = v2(); path.cubic_to(c0, c1, v2()); }
        else if (name == "p_arc_to")
        {
            const Vec2 to = v2();
            const float rx = f(), ry = f(), rot = f();
            const bool large = n() != 0;
            path.arc_to(to, rx, ry, rot, large, n() != 0);
        }
        else if (name == "p_arc_centre") { const Vec2 c = v2(); const float r = f(), a0 = f(); path.arc_centre(c, r, a0, f()); }
        else if (name == "p_close") path.close();
        else if (name == "p_close_contour") { const int i = (int)n(); if (i >= 0 && i < path.contour_count()) path.close_contour(i); }
        else if (name == "p_svg")
        {
            std::string rest;
            std::getline(*in, rest);
            if (!rest.empty() && rest[0] == ' ')
                rest.erase(0, 1);
            std::string err;
            R.i(parse_svg_path(rest.c_str(), path, &err));
            R.bytes(err.data(), err.size());
        }
        else if (name == "p_dump")
        {
            R.i(path.contour_count());
            for (int i = 0; i < path.contour_count(); ++i)
            {
                R.i(path.contour_size(i));
                R.i(path.contour_closed(i));
                R.i(path.contour_dot(i));
                for (int k = 0; k < path.contour_size(i); ++k)
                {
                    R.f(path.contour(i)[k].x);
                    R.f(path.contour(i)[k].y);
                }
            }
            Vec2 lo, hi;
            path.bounds(lo, hi);
            R.f(lo.x); R.f(lo.y); R.f(hi.x); R.f(hi.y);
            R.f(path.current().x); R.f(path.current().y);
        }
        else if (name == "fill_path") { const uint32_t col = (uint32_t)n(); fill_path(dl, path, col, (FillRule)n()); }
        else if (name == "stroke_path")
        {
            const uint32_t col = (uint32_t)n();
            StrokeStyle s;
            s.width = f(); s.cap = (Cap)n(); s.join = (Join)n(); s.miter_limit = f(); s.miter_clip = n() != 0;
            stroke_path(dl, path, col, s);
        }
        else if (name == "stroke_overlaps") R.i(stroke_overlaps(path, f()));
        else if (name == "p_dash")
        {
            const float off = f();
            const int   k   = (int)n();
            std::vector<float> pat;
            for (int i = 0; i < k; ++i)
                pat.push_back(f());
            Path dashed;
            dash_path(path, pat.data(), (int)pat.size(), off, dashed);
            path = dashed;
        }
        else if (name == "p_split")
        {
            Path split;
            const bool did = split_crossings(path, (FillRule)n(), split);
            R.i(did);
            if (did)
                path = split;
        }
        else if (name == "p_contains") { const Vec2 q = v2(); R.i(path_fill_contains(path, q, (FillRule)n())); }
        // ---- gradients (dil_gradient.cpp) ----
        else if (name == "grad_begin")
        {
            gspec = GradientSpec{};
            gspec.kind = (GradientKind)n(); gspec.spread = (GradientSpread)n();
            gspec.p0 = v2(); gspec.p1 = v2(); gspec.center = v2(); gspec.radius = f(); gspec.focal = v2();
            gspec.focal_radius = f(); gspec.scale = v2(); gspec.angle_deg = f(); gspec.clockwise = n() != 0;
            gstops.clear();
            const int k = (int)n();
            for (int i = 0; i < k; ++i)
            {
                GradientStop s;
                s.at = f();
                s.col = (uint32_t)n();
                gstops.push_back(s);
            }
            gspec.stops = gstops.data();
            gspec.count = (int)gstops.size();
            gopen = begin_gradient(dl, gspec, gmark);
            R.i(gopen);
            R.u32(gmark);
        }
        else if (name == "grad_end") { if (gopen) end_gradient(dl, gspec, gmark); gopen = false; }
        // ---- box shadows, colour matrices ----
        else if (name == "rect_shadow")
        {
            RectShadowSpec s;
            s.a = v2(); s.b = v2(); s.offset = v2(); s.blur = f(); s.spread = f(); s.radii = corners();
            s.color = (uint32_t)n(); s.aa = f();
            draw_rect_shadow(dl, s);
        }
        else if (name == "gauss_shadow")
        {
            const Vec2 a = v2(), b = v2();
            const Corners r = corners();
            const float radius = f();
            const Vec2 off = v2();
            const uint32_t col = (uint32_t)n();
            draw_gaussian_shadow(dl, a, b, r, radius, off, col, n() != 0);
        }
        else if (name == "cm")
        {
            const float b = f(), c = f(), s = f(), z = f();
            const uint32_t zc = (uint32_t)n();
            const float g = f(), d = f();
            const uint32_t oc = (uint32_t)n();
            namespace cm = color_matrix;
            const ColorMatrix all[] = { cm::brightness(b), cm::contrast(c), cm::saturation(s), cm::desaturate(d),
                                        cm::overlay(oc), cm::colorize(zc, z), cm::gamma(g), cm::multi(b, c, s, z, zc),
                                        cm::brightness(b).then(cm::contrast(c)).then(cm::gamma(g)) };
            for (const ColorMatrix& m : all)
            {
                const VariantParams p = m.params();
                for (float x : p.p)
                    R.f(x);
            }
        }
#ifdef DRAW_RUN_GL
        else if (name == "tex_dump") {}   // the textures are the GPU's: the pictures say
#else
        else if (name == "tex_dump")
        {
            const TextureId t = (TextureId)n();
            auto it = gpu::g_null.find(t);
            R.i(it != gpu::g_null.end());
            if (it != gpu::g_null.end())
            {
                R.i(it->second.w); R.i(it->second.h); R.i((int)it->second.fmt);
                R.bytes(it->second.px.data(), it->second.px.size());
            }
            R.u32(texture_version(t));
        }
#endif
        else if (name == "fill_stencil") { const uint32_t col = (uint32_t)n(); fill_path_stencil(dl, path, col, (FillRule)n()); }
        else if (name == "dump") dump();
        else if (font_op(name)) {}
        else
        {
            fprintf(stderr, "unknown op %s\n", name.c_str());
            exit(2);
        }
    }
};

int main()
{
#ifdef DRAW_RUN_GL
    if (!make_gl_context() || !gpu::init())
    {
        fprintf(stderr, "no graphics context\n");
        return 3;
    }
    // The scripts name textures by small made-up numbers (3, 4, 7): sixteen real ones
    // first, each with pixels of its own, so those names are textures whose contents are
    // defined -- a name that is some later texture's, not yet drawn, reads whatever the
    // GPU had there.
    for (int j = 0; j < 16; ++j)
    {
        uint8_t px[4 * 4 * 4];
        for (int k = 0; k < 64; ++k)
            px[k] = (k & 3) == 3 ? 255 : (uint8_t)(j * 53 + k * 29 + 17);
        gpu::create_texture(4, 4, gpu::Format::RGBA8, px);
    }
#endif
    std::string path;
    int count = 0;
    while (std::getline(std::cin, path))
    {
        if (!path.empty() && path.back() == '\r')
            path.pop_back();
        if (path.size() >= 3 && (unsigned char)path[0] == 0xEF)
            path = path.substr(3);
        if (path.empty())
            continue;
        std::ifstream f(path);
        if (!f)
        {
            printf("%s unreadable\n", path.c_str());
            continue;
        }
        // a fresh state per script: the shared draw state and texture versions too
        draw_shared() = DrawShared{};
        quiet_texture_notes(false);
        Run* r = new Run;
        r->R.trace = getenv("DRAW_DETAIL") != nullptr;
        std::string line;
        while (std::getline(f, line))
        {
            std::istringstream ls(line);
            std::string name;
            if (!(ls >> name) || name[0] == '#')
                continue;
            r->in = &ls;
            r->op(name);
        }
        r->dump();
#ifdef DRAW_RUN_GL
        // The frame as the GPU draws it, twice: the second finds the first's layers kept.
        // Then the layer statistics of the second.
        Hash G;
        for (int pass = 0; pass < 2; ++pass)
        {
            std::vector<uint8_t> px;
            G.i(gpu::render_to_rgba(r->dl, 640, 480, px));
            G.bytes(px.data(), px.size());
        }
        G.i(gpu::last_stats().layers_drawn); G.i(gpu::last_stats().layers_cached); G.i(gpu::last_stats().effect_passes);
        // ...then only a damaged rectangle of it (P14), cleared first; and once more by a
        // host that owns the context (no state asked for or put back)
        {
            DrawShared& sh = draw_shared();
            const DrawShared was = sh;
            sh.partial = true;
            sh.partial_clear = true;
            sh.damage.x0 = 100.0f; sh.damage.y0 = 80.5f; sh.damage.x1 = 400.25f; sh.damage.y1 = 300.0f;
            sh.clear[0] = 0.2f; sh.clear[1] = 0.3f; sh.clear[2] = 0.4f; sh.clear[3] = 1.0f;
            std::vector<uint8_t> px;
            G.i(gpu::render_to_rgba(r->dl, 640, 480, px));
            G.bytes(px.data(), px.size());
            sh = was;
            sh.gl_keep_host_state = false;
            G.i(gpu::render_to_rgba(r->dl, 640, 480, px));
            G.bytes(px.data(), px.size());
            sh = was;
        }
#ifdef DRAW_RUN_D3D
        // ...and into the windows: the main one whole, then only its damage over what the
        // buffer kept, presented as that much; now and then at another size first; the
        // second window and the see-through one
        {
            DrawShared& sh = draw_shared();
            const DrawShared was = sh;
            if (count % 5 == 4)
                gpu::d3d11::resize(g_win, 320, 240);
            window_frame(G, g_win, r->dl, 640, 480, false, nullptr);
            sh.partial = true;
            sh.partial_clear = true;
            sh.damage.x0 = 100.0f; sh.damage.y0 = 80.5f; sh.damage.x1 = 400.25f; sh.damage.y1 = 300.0f;
            sh.clear[0] = 0.2f; sh.clear[1] = 0.3f; sh.clear[2] = 0.4f; sh.clear[3] = 1.0f;
            window_frame(G, g_win, r->dl, 640, 480, true, &sh.damage);
            sh = was;
            window_frame(G, count % 2 ? g_win2 : g_win3, r->dl, 200, 150, false, nullptr);
        }
        ++count;
#endif
        printf("%s%s%s%s%s%s%s\n", path.c_str(), r->V.text("V").c_str(), r->I.text("I").c_str(), r->C.text("C").c_str(),
               r->P.text("P").c_str(), r->R.text("R").c_str(), G.text("G").c_str());
#else
        printf("%s%s%s%s%s%s\n", path.c_str(), r->V.text("V").c_str(), r->I.text("I").c_str(), r->C.text("C").c_str(),
               r->P.text("P").c_str(), r->R.text("R").c_str());
#endif
        fflush(stdout);
        delete r;
    }
#ifdef DRAW_RUN_VK
    // Last: a lost device, and everything made again.
    {
        Hash G;
        DrawList dl;
        ClipRect whole;
        whole.x0 = 0.0f; whole.y0 = 0.0f; whole.x1 = 640.0f; whole.y1 = 480.0f;
        dl.begin(whole);
        dl.add_rect_filled(Vec2(20.0f, 30.0f), Vec2(300.5f, 200.25f), 0xFF3060C0u);
        dl.add_rect_filled(Vec2(150.0f, 100.0f), Vec2(600.0f, 440.0f), 0x80108040u);
        const int gen = gpu::generation();
        graphics_lost();
        G.i(gpu::ready());
        G.i(gpu::generation() - gen);
        G.i(gpu::init());
        std::vector<uint8_t> px;
        G.i(gpu::render_to_rgba(dl, 640, 480, px));
        G.bytes(px.data(), px.size());
        gpu::shutdown();
        G.i(gpu::ready());
        printf("end%s\n", G.text("G").c_str());
    }
#endif
#ifdef DRAW_RUN_D3D
    // Last: a lost device. Everything is made again by the next begin(); a list of its
    // own is drawn into each window, then the windows go, the main one last.
    {
        Hash G;
        DrawList dl;
        ClipRect whole;
        whole.x0 = 0.0f; whole.y0 = 0.0f; whole.x1 = 640.0f; whole.y1 = 480.0f;
        dl.begin(whole);
        dl.add_rect_filled(Vec2(20.0f, 30.0f), Vec2(300.5f, 200.25f), 0xFF3060C0u);
        dl.add_rect_filled(Vec2(150.0f, 100.0f), Vec2(600.0f, 440.0f), 0x80108040u);
        const int gen = gpu::generation();
        gpu::d3d11::simulate_loss();
        G.i(gpu::ready());
        window_frame(G, g_win, dl, 640, 480, false, nullptr);
        G.i(gpu::generation() - gen);
        G.i(gpu::ready());
        window_frame(G, g_win2, dl, 200, 150, false, nullptr);
        window_frame(G, g_win3, dl, 200, 150, false, nullptr);
        std::vector<uint8_t> px;
        G.i(gpu::render_to_rgba(dl, 640, 480, px));
        G.bytes(px.data(), px.size());
        gpu::d3d11::destroy(g_win3);
        gpu::d3d11::destroy(g_win2);
        G.i(gpu::ready());
        gpu::d3d11::destroy(g_win);
        G.i(gpu::ready());
        G.i(gpu::generation() - gen);
        printf("end%s\n", G.text("G").c_str());
    }
#endif
    return 0;
}
