#include "dil/runtime/dil.h"
#include "dil/runtime/dil_screen.h"
#include "dil/runtime/dil_toast.h"
#include "dil/runtime/dil_settings.h"
#include "dil/notify/dil_notify.h"
#include "dil/work/dil_work.h"
// Work.*: NOT linked. These answer as dil_work_none does (nothing is scheduled or
// downloaded), so a script cannot do either on the machine.
namespace dil { namespace work {
bool schedule_simple(const std::string&, const std::string&, double, double) { return false; }
void cancel(const std::string&) {}
int download_simple(const std::string&, const std::string&, const std::string&) { return 0; }
int system_download_simple(const std::string&, const std::string&, const std::string&) { return 0; }
void cancel_download(int64_t) {}
}} // namespace dil::work

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <vector>
#include <map>

#include "dil/render/dil_gpu.h"


// A null GPU, as rdil-render's: textures kept as pixels, numbered from 1, a version noted on
// every create and update. What the font atlas, the gradients and the pictures reach.
namespace dil {
namespace gpu {
struct NullTex
{
    int                  w = 0, h = 0;
    Format               fmt = Format::R8;
    std::vector<uint8_t> px;
    bool                 mipmapped = false;
};
static std::map<TextureId, NullTex> g_null;
static TextureId                    g_null_next = 1;
int  generation() { return 1; }
bool ready() { return true; }
void lost() { g_null.clear(); }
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
bool make_mipmapped(TextureId tex)
{
    auto it = g_null.find(tex);
    if (it == g_null.end())
        return false;
    it->second.mipmapped = true;
    return true;
}
// (no backend: nothing is rendered to pixels here)
bool render_to_rgba(const DrawList&, int, int, std::vector<uint8_t>&) { return false; }
} // namespace gpu
} // namespace dil

static std::string g_runner_clipboard;
// ...and its HTML and MIME halves (dil_clipboard_rich.h), the runner's own too, in memory:
// dil_clipboard_mime.cpp asks the platform for them, and the platform here is this file.
static std::string g_runner_clip_html;
static std::map<std::string, std::string> g_runner_clip_data;
namespace dil { namespace platform { namespace clip {
bool read_html(std::string& html) { html = g_runner_clip_html; return !html.empty(); }
bool write_html(const std::string& html, const std::string& plain)
{
    g_runner_clip_data.clear();
    g_runner_clip_html = html;
    g_runner_clipboard = plain;
    return true;
}
void formats(std::vector<std::string>& out)
{
    out.clear();
    if (!g_runner_clipboard.empty()) out.push_back("text/plain");
    if (!g_runner_clip_html.empty()) out.push_back("text/html");
    for (const auto& kv : g_runner_clip_data) out.push_back(kv.first);
}
bool read_data(const std::string& mime, std::string& out)
{
    const auto it = g_runner_clip_data.find(mime);
    if (it == g_runner_clip_data.end()) return false;
    out = it->second;
    return true;
}
bool write_data(const std::string& mime, const std::string& bytes)
{
    g_runner_clipboard.clear();
    g_runner_clip_html.clear();
    g_runner_clip_data.clear();
    g_runner_clip_data[mime] = bytes;
    return true;
}
} } } // namespace dil::platform::clip
namespace dil {
// The editors' clipboard (dil_text_edit.h), the runner's own: see CMakeLists.txt.
std::string clipboard_text() { return g_runner_clipboard; }
void set_clipboard_text(const std::string& text) { g_runner_clipboard = text; }
} // namespace dil

namespace {

struct Hash
{
    uint64_t h = 1469598103934665603ull;
    uint64_t n = 0;
    void bytes(const void* p, size_t len)
    {
        const uint8_t* b = (const uint8_t*)p;
        for (size_t i = 0; i < len; ++i)
        {
            h ^= b[i];
            h *= 1099511628211ull;
        }
        n += len;
    }
    void u32(uint32_t v) { bytes(&v, 4); }
    void f(float v) { uint32_t u; memcpy(&u, &v, 4); u32(v != v ? 0x7FC00000u : u); }
};

uint32_t bits(float v) { uint32_t u; memcpy(&u, &v, 4); return u; }

double num(const std::string& v) { return atof(v.c_str()); }

// A string written as hex ("-" is the empty one).
std::string text(const std::string& v)
{
    std::string out;
    if (v == "-")
        return out;
    for (size_t i = 0; i + 1 < v.size(); i += 2)
        out += (char)strtol(v.substr(i, 2).c_str(), nullptr, 16);
    return out;
}

} // namespace (closed for a declaration in DIL's own: one inside this one would hide `dil`)
namespace dil {
void date_test_set_now(int64_t utc_ms);   // dil_date.cpp, under DIL_TEST_HOOKS
}
namespace {
// 2026-01-15 12:00:00 UTC: every script's clock starts here and moves with its frames
constexpr int64_t kTestNow = 1768478400000;

bool   g_trace = false;
double g_time  = 0.0;

void frames(const dil::Item& it, Hash& R, int depth)
{
    R.f(it.frame.x); R.f(it.frame.y); R.f(it.frame.w); R.f(it.frame.h);
    if (g_trace)
        fprintf(stderr, "%*sitem %08x %08x %08x %08x\n", depth * 2, "", bits(it.frame.x), bits(it.frame.y), bits(it.frame.w), bits(it.frame.h));
    if (g_trace && it.paint_cache)
        fprintf(stderr, "%*scache\n", depth * 2, "");
    // when it last changed how it draws (cache_diff.py compares the frames it moved in)
    if (g_trace)
        fprintf(stderr, "%*sstamp %u\n", depth * 2, "", it.paint_stamp_);
    // what a Text says: a value read at another moment shows here (SCREEN_DETAIL only)
    if (g_trace)
        if (const dil::Text* t = dynamic_cast<const dil::Text*>(&it))
            fprintf(stderr, "%*stext %s\n", depth * 2, "", t->text.c_str());
    if (const std::vector<dil::Item*>* kids = it.child_list())
        for (const dil::Item* k : *kids)
            if (k)
                frames(*k, R, depth + 1);
}

// The platform's facts are the process's here: back to a fresh process's before a screen
// is made (rdil's are the context's, and each script has its own).
void reset_platform()
{
    dil::date_test_set_now(kTestNow);   // before the screen is made
    g_runner_clipboard.clear();
    g_runner_clip_html.clear();
    g_runner_clip_data.clear();
    dil::screen::set_size(360.0f, 640.0f);
    dil::screen::set_dark(false);
    dil::screen::set_keyboard(0.0f);
    dil::app::set_state(dil::app::State::Active);
    dil::clipboard::set_text(std::string());
    dil::platform::set_full_screen(false);
    dil::platform::set_edge_to_edge(false);
    dil::platform::set_hide_navigation(false);
    dil::platform::set_top_gap_color(0);
    dil::notify::test_reset_taps();
}

// A tap was posted: the next frame runs DIL's frame tasks, as a host does at the top of
// every frame. Only then, so the other screens' frames are as they were.
bool g_tap_posted = false;

// `plat <fact> <values>`: what a host tells the app.
void plat(std::istringstream& ls)
{
    std::string what;
    double a = 0, b = 0;
    ls >> what >> a >> b;
    if (what == "dark") dil::screen::set_dark(a != 0);
    else if (what == "size") dil::screen::set_size((float)a, (float)b);
    else if (what == "keyboard") dil::screen::set_keyboard((float)a);
    else if (what == "app") dil::app::set_state((dil::app::State)(int)a);
    else if (what == "tap")
    {
        // posted, as a platform's tap is: the next frame has it
        dil::notify::Tap tap;
        tap.payload = "t" + std::to_string((int)a);
        dil::notify::deliver_tap(tap);
        g_tap_posted = true;
    }
}

// One script through one screen: `set` is its setters by name.
template <class S, class Set>
void drive(S& s, const std::string& script, Hash& R, Set set)
{
    dil::input::reset();   // no point left down by the script before
    dil::reset_paint_cache_counters();   // the process's here; rdil's are each context's
    dil::toast::cancel_all();            // ...and so are its toasts
    // ...nor its time: the Rust runner's clock starts at 0 every script, and a Timer's
    // count or a caret's blink rounds differently at another absolute time
    g_time = 0.0;
    dil::date_test_set_now(kTestNow);
    dil::set_frame_time(0.016f, g_time);
    {
        // ...nor its keys: which of two ambiguous Shortcuts is next, a Back half taken, how
        // the focus last arrived -- all the process's (as tools/ui-parity does it)
        dil::Ctx none;
        dil::ItemContainer nothing;
        dil::Shortcut one, two;
        one.set_sequence_text("Ctrl+Alt+F12");
        two.set_sequence_text("Ctrl+Alt+F12");
        nothing.add(&one);
        nothing.add(&two);
        dil::input::leave(0.0);
        dil::input::set_held_modifiers(0);
        const int held = dil::keys::ControlModifier | dil::keys::AltModifier;
        dil::input::key(true, dil::keys::Key_F12, held, nullptr, false, 0.0);
        dil::input::key(false, dil::keys::Key_F12, held, nullptr, false, 0.0);
        dil::input::key(true, dil::keys::Key_Escape, 0, nullptr, false, 0.0);
        dil::input::key(false, dil::keys::Key_Escape, 0, nullptr, false, 0.0);
        dil::input::begin_frame(none);
        dil::route_input(none, nothing);
        dil::input::end_frame();
        nothing.set_focus(true);
        nothing.set_focus(false);
    }
    std::istringstream in(script);
    std::string line;
    while (std::getline(in, line))
    {
        std::istringstream ls(line);
        std::string op;
        if (!(ls >> op))
            continue;
        if (g_trace)
            fprintf(stderr, "> %s\n", line.c_str());
        if (op == "set")
        {
            std::string name, v;
            ls >> name >> v;
            set(s, name, v);
        }
        else if (op == "press" || op == "move" || op == "release" || op == "press2" || op == "move2" || op == "release2")
        {
            // a finger; the ops ending in 2 are a second one
            double x = 0, y = 0;
            ls >> x >> y;
            const int id = op.back() == '2' ? 2 : 1;
            if (op[0] == 'p') dil::input::press(id, (float)x, (float)y, g_time);
            else if (op[0] == 'm') dil::input::move(id, (float)x, (float)y, g_time);
            else dil::input::release(id, (float)x, (float)y, g_time);
        }
        else if (op == "wheel")
        {
            double x = 0, y = 0, dx = 0, dy = 0;
            ls >> x >> y >> dx >> dy;
            dil::input::wheel((float)x, (float)y, (float)dx, (float)dy, g_time);
        }
        else if (op == "hover")
        {
            double x = 0, y = 0;
            ls >> x >> y;
            dil::input::hover((float)x, (float)y, g_time);
        }
        else if (op == "key")
        {
            // a key: down, its code, the keys held, what it types ("-" nothing), a repeat
            int down = 0, code = 0, mods = 0, rep = 0;
            std::string text;
            ls >> down >> code >> mods >> text >> rep;
            dil::input::key(down != 0, code, mods, text == "-" ? nullptr : text.c_str(), rep != 0, g_time);
        }
        else if (op == "leave") dil::input::leave(g_time);
        else if (op == "plat") plat(ls);
        else if (op == "mods")
        {
            int m = 0;
            ls >> m;
            dil::input::set_held_modifiers(m);
        }
        else if (op == "fast")
        {
            // a frame only fast animations asked for: last frame's list, rewritten
            g_time += 0.016;
            dil::date_test_set_now(kTestNow + (int64_t)(g_time * 1000.0));
            dil::set_frame_time(0.016f, g_time);
            const bool ok = dil::fast_frame(0.016f);
            R.u32(ok ? 1u : 0u);
            if (g_trace)
                fprintf(stderr, "fast: %s\n", ok ? "true" : "false");
            if (ok)
            {
                for (const dil::DrawVert& v : dil::draw_list().vertices())
                {
                    R.f(v.pos.x); R.f(v.pos.y); R.f(v.uv.x); R.f(v.uv.y); R.u32(v.col);
                    if (g_trace)
                        fprintf(stderr, "v %08x %08x %08x %08x %08x\n", bits(v.pos.x), bits(v.pos.y), bits(v.uv.x), bits(v.uv.y), v.col);
                }
                const dil::ClipRect d = dil::fast_frame_damage();
                R.f(d.x0); R.f(d.y0); R.f(d.x1); R.f(d.y1);
                if (g_trace)
                    fprintf(stderr, "damage %08x %08x %08x %08x\n", bits(d.x0), bits(d.y0), bits(d.x1), bits(d.y1));
            }
        }
        else if (op == "frame")
        {
            double w = 0, h = 0, scale = 1;
            ls >> w >> h >> scale;
            g_time += 0.016;
            dil::date_test_set_now(kTestNow + (int64_t)(g_time * 1000.0));
            dil::set_frame_time(0.016f, g_time);
            dil::set_display(dil::Rect{ 0.0f, 0.0f, (float)w, (float)h });
            // (the screen's own frame: the one whose list fast frames rewrite)
            dil::Frame f = dil::begin_fullscreen((float)scale, dil::Rect{ 0.0f, 0.0f, (float)w, (float)h });
#if defined(SCREEN_CONTROLS)
            // (the controls' run: every frame, as a host does -- a SwipeView's or a TabBar's
            // watch of its row, a SplitView's of its panes, are frame tasks)
            g_tap_posted = false;
            dil::run_frame_tasks();
#else
            if (g_tap_posted)
            {
                g_tap_posted = false;
                dil::run_frame_tasks();
            }
#endif
            dil::test_wait_for_decodes();   // a background load lands on the same frame each run
            s.build(f.ctx);
            dil::end(f);
            frames(s.root(), R, 0);
            const dil::DrawList& dl = dil::draw_list();
            for (const dil::DrawVert& v : dl.vertices())
            {
                R.f(v.pos.x); R.f(v.pos.y); R.f(v.uv.x); R.f(v.uv.y); R.u32(v.col);
                if (g_trace)
                    fprintf(stderr, "v %08x %08x %08x %08x %08x\n", bits(v.pos.x), bits(v.pos.y), bits(v.uv.x), bits(v.uv.y), v.col);
            }
            for (dil::DrawIdx i : dl.indices())
                R.u32(i);
            for (const dil::DrawCmd& k : dl.commands())
            {
                if (k.elem_count == 0)
                    continue;
                R.f(k.clip.x0); R.f(k.clip.y0); R.f(k.clip.x1); R.f(k.clip.y1);
                R.u32(k.tex); R.u32(k.idx_offset); R.u32(k.elem_count);
                if (g_trace)
                    fprintf(stderr, "cmd %08x %08x %08x %08x tex %u at %u count %u\n", bits(k.clip.x0), bits(k.clip.y0), bits(k.clip.x1), bits(k.clip.y1), k.tex, k.idx_offset, k.elem_count);
            }
            if (g_trace)
            {
                const dil::PaintCacheCounters k = dil::paint_cache_counters();
                fprintf(stderr, "caches: replayed %llu recorded %llu culled %llu miss %llu %llu %llu epochs %llu\n", k.replayed, k.recorded, k.culled, k.miss_stamp, k.miss_context, k.miss_watch, k.epochs);
            }
            if (g_trace)
                fprintf(stderr, "frame: %zu vertices %zu indices hash %016llx\n", dl.vertices().size(), dl.indices().size(), (unsigned long long)R.h);
        }
    }
}

} // namespace
