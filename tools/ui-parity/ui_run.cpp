// DIL's side of rdil-ui's layout parity check (run.ps1): gen.py's scripts through DIL's own
// Item and Rectangle, one line of hashes a script. crates/rdil-ui/examples/ui_run.rs is
// the Rust twin and says the same.
#include "dil/runtime/dil.h"
#include "dil/runtime/dil_easing.h"
#include "dil/runtime/dil_builtins.h"
#include "dil/runtime/dil_anim.h"
#include "dil/render/dil_gpu.h"
#include "dil/runtime/dil_handlers.h"

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include <fstream>
#include <chrono>
#include <iostream>
#include <thread>
#include <map>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

using namespace dil;

static uint32_t bits(float v)
{
    uint32_t u;
    memcpy(&u, &v, 4);
    return u;
}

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
} // namespace gpu
} // namespace dil

// What dil_image.cpp asks of the host and the platform: no assets, no low-memory calls.
namespace dil {
// dil_screen.cpp is not linked here: there is the one window, and nothing to look up
WindowOfHook window_of_hook() { return nullptr; }
bool read_asset(const char*, std::vector<uint8_t>&) { return false; }
namespace app {
void add_low_memory_hook(void (*)()) {}
} // namespace app
} // namespace dil

// dil_rich.cpp and dil_markdown.cpp also hold the editors' markup, which nothing here makes:
// what they call of TextEdit, without the editor's own sources.
void dil::TextEdit::set_rich(const std::string&, const RichSpan*, int) {}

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
    void i(int v) { u32((uint32_t)v); }
    // (a NaN by one name: which NaN arithmetic leaves is the machine's business)
    void f(float v) { uint32_t u; memcpy(&u, &v, 4); u32(v != v ? 0x7FC00000u : u); }
};

const char* const kKinds[] = { "item", "rect", "vlayout", "hlayout", "gridlayout", "row", "column", "flow", "grid", "stack",
                               "text", "richtext", "mdtext", "image", "borderimage", "animatedimage" };
enum { kItem, kRect, kVLayout, kHLayout, kGridLayout, kRow, kColumn, kFlow, kGrid, kStack, kText, kRichText, kMdText, kImage,
       kBorderImage, kAnimatedImage, kKindCount };
bool is_text(int k) { return k >= kText && k <= kMdText; }
bool is_image(int k) { return k == kImage || k == kBorderImage || k == kAnimatedImage; }

// What `image://probe/<w>x<h>x<seed>` is: a pattern worked out from its id, the same in
// the Rust runner.
bool probe_size(const char* id, int& w, int& h, unsigned& seed)
{
    w = h = 0;
    seed = 0;
    return sscanf(id, "%dx%dx%u", &w, &h, &seed) == 3 && w > 0 && h > 0 && w <= 512 && h <= 512;
}
void probe_fill(std::vector<uint8_t>& rgba, int w, int h, unsigned seed)
{
    rgba.resize((size_t)w * h * 4);
    for (int y = 0; y < h; ++y)
        for (int x = 0; x < w; ++x)
        {
            uint8_t* p = &rgba[((size_t)y * w + x) * 4];
            p[0] = (uint8_t)(x * 7 + seed);
            p[1] = (uint8_t)(y * 5 + seed * 3);
            p[2] = (uint8_t)((x ^ y) + seed);
            p[3] = (seed & 1) ? 255 : (uint8_t)(128 + ((x + y) & 127));
        }
}
bool probe_pixels(const char* id, std::vector<uint8_t>& rgba, int& w, int& h)
{
    unsigned seed;
    if (!probe_size(id, w, h, seed))
        return false;
    probe_fill(rgba, w, h, seed);
    return true;
}
// ...and `image://sized/<seed>`: made at the size asked for (16 where none is).
bool probe_sized(const char* id, int want_w, int want_h, std::vector<uint8_t>& rgba, int& w, int& h)
{
    const unsigned seed = (unsigned)atoi(id);
    if (seed == 0)
        return false;
    w = want_w > 0 ? (want_w > 256 ? 256 : want_w) : 16;
    h = want_h > 0 ? (want_h > 256 ? 256 : want_h) : 16;
    probe_fill(rgba, w, h, seed);
    return true;
}

// Bytes written as hex, so a script line stays one of words.
std::string unhex(const std::string& h)
{
    std::string out;
    for (size_t i = 0; i + 1 < h.size(); i += 2)
        out += (char)strtol(h.substr(i, 2).c_str(), nullptr, 16);
    return out;
}

// An Item that is only an Item: ItemContainer is what `Item` is.
struct Run
{
    std::vector<std::unique_ptr<Item>>          items;
    std::vector<int>                            kinds;
    std::vector<std::unique_ptr<LayoutAttached>> layouts;
    std::vector<std::unique_ptr<GradientDef>>     gradients;
    std::vector<std::unique_ptr<GradientStopDef>> stops;
    std::vector<std::unique_ptr<TransformList>>   lists;
    std::vector<std::unique_ptr<TransformStep>>   steps;
    std::vector<std::unique_ptr<PaintCache>>      caches;
    DrawList                                      dl;
    // (after the items: a handler leaves its item's list as it goes)
    std::vector<Flickable*>                       flicks;
    std::vector<ScrollBar*>                       bars;
    std::vector<Anim>                             anims;
    // Animation elements: what each fires is 600000 + 4 * n + which (0 started, 1 stopped,
    // 2 finished, 3 its action). The properties they move are eight slots of four floats,
    // each with where a Behavior's change would be going.
    struct Ani
    {
        std::unique_ptr<Animation> a;
        std::vector<AnimProp>      props;
        int                        say = 0;   // bit 0: its `started` stops it
        bool                       held = false;   // in a group
    };
    std::vector<Ani>                              anis;
    // properties a Behavior moves: each with how many floats it is
    std::vector<std::unique_ptr<AnimTree>>        trees;
    std::vector<int>                              tree_widths;
    std::vector<std::unique_ptr<int>>             ani_tags;
    static float (&slots())[8][4] { static float v[8][4] = {}; return v; }
    static float (&slot_aims())[8][4] { static float v[8][4] = {}; return v; }
    static std::vector<Ani>*& all_anis() { static std::vector<Ani>* v = nullptr; return v; }
    // how many floats each slot is: an animation writes only that many (the rest of what it
    // hands over is whatever was on its stack)
    static int slot_width(int n) { static const int w[8] = { 1, 1, 1, 2, 4, 4, 1, 2 }; return w[n & 7]; }
    template <int N> static void slot_write(void*, const float* v)
    {
        fired().push_back(700000 + N);
        for (int q = 0; q < slot_width(N); ++q)
        {
            slots()[N][q] = v[q];
            fired_args().push_back(v[q]);
        }
    }
    template <int N> static void slot_read(void*, float* v)
    {
        for (int q = 0; q < 4; ++q)
            v[q] = slots()[N][q];
    }
    template <int N> static bool slot_target(void*, float* v)
    {
        for (int q = 0; q < 4; ++q)
            v[q] = slot_aims()[N][q];
        return true;
    }
    static AnimProp slot_prop(int n, bool aimed, int channels)
    {
        static void (*const w[8])(void*, const float*) = { &slot_write<0>, &slot_write<1>, &slot_write<2>, &slot_write<3>, &slot_write<4>, &slot_write<5>, &slot_write<6>, &slot_write<7> };
        static void (*const r[8])(void*, float*) = { &slot_read<0>, &slot_read<1>, &slot_read<2>, &slot_read<3>, &slot_read<4>, &slot_read<5>, &slot_read<6>, &slot_read<7> };
        static bool (*const t[8])(void*, float*) = { &slot_target<0>, &slot_target<1>, &slot_target<2>, &slot_target<3>, &slot_target<4>, &slot_target<5>, &slot_target<6>, &slot_target<7> };
        AnimProp p{ w[n & 7], r[n & 7] };
        p.target   = aimed ? t[n & 7] : nullptr;
        p.channels = channels;
        return p;
    }
    static void on_ani_fire(void* tag)
    {
        const int t = *(int*)tag;
        fired().push_back(t);
        Ani& x = (*all_anis())[(size_t)((t - 600000) / 4)];
        if ((t - 600000) % 4 == 0 && (x.say & 1))
            x.a->stop();
    }
    std::vector<int>                              anim_widths;
    static int& pull_mode() { static int m = 0; return m; }
    static void pull_source(pull::Look& l) { l.mode = pull_mode(); }
    struct Held
    {
        char                            kind;   // t tap, h hover, w wheel, d drag
        std::unique_ptr<PointerHandler> h;
        int                             target = -1;   // a drag's target, an index of items
        MouseArea*                      area   = nullptr;   // a: the item it is
        int                             refuse = 0;    // a: the handlers that say `accepted = false`, a bit each
    };
    static std::vector<Held>*& all() { static std::vector<Held>* v = nullptr; return v; }
    static void refuse(int tag)
    {
        Held& x = (*all())[(size_t)(tag / 16)];
        if (x.area && (x.refuse >> (tag % 16)) & 1)
            x.area->accepted = false;
    }
    static void on_mouse_fire(void* tag, float x, float y, int button)
    {
        fired().push_back(*(int*)tag);
        for (float v : { x, y, (float)button })
            fired_args().push_back(v);
        refuse(*(int*)tag);
    }
    std::vector<Held>                             handlers;
    std::vector<std::unique_ptr<int>>             tap_tags;   // what a callback is told: handler * 4 + which
    static std::vector<int>&                      fired() { static std::vector<int> v; return v; }
    static std::vector<float>&                    fired_args() { static std::vector<float> v; return v; }
    static void on_fire(void* tag) { fired().push_back(*(int*)tag); }
    // DropAreas: callbacks fire as 300000 + 16 * area + which (0 entered, 1 exited, 2 moved,
    // 3 dropped, 4 files, 5 text); `say` holds two bits for each of 0, 2 and 3: 1 refuses,
    // 2 accepts a copy, 3 accepts what is proposed. A drag's end: 400000 + drag, its action.
    struct Drop
    {
        DropArea* a   = nullptr;
        int       say = 0;
    };
    std::vector<Drop>                             drops;
    std::vector<std::unique_ptr<DragAttached>>    drags;
    std::vector<std::unique_ptr<int>>             drop_tags;
    static std::vector<Drop>*& all_drops() { static std::vector<Drop>* v = nullptr; return v; }
    static void on_drop_fire(void* tag, float x, float y)
    {
        const int t = *(int*)tag;
        fired().push_back(t);
        fired_args().push_back(x);
        fired_args().push_back(y);
        Drop& d = (*all_drops())[(size_t)((t - 300000) / 16)];
        const int say = (d.say >> (((t - 300000) % 16) * 2)) & 3;
        if (say == 1) d.a->drop_accepted = false;
        else if (say == 2) d.a->accept_action(CopyAction);
        else if (say == 3) d.a->accept_proposed();
    }
    // MultiPointTouchAreas: 500000 + 16 * area + which (0 pressed, 1 updated, 2 released,
    // 3 canceled), how many points, then each one's id and whether it is down
    std::vector<MultiPointTouchArea*>             touches;
    static void on_touch_fire(void* tag, const std::vector<TouchPoint>& pts)
    {
        fired().push_back(*(int*)tag);
        fired().push_back((int)pts.size());
        for (const TouchPoint& t : pts)
        {
            fired().push_back(t.pointId * 2 + (int)t.pressed);
            for (float v : { t.x, t.y, t.startX, t.startY, t.previousX, t.previousY })
                fired_args().push_back(v);
        }
    }
    static void on_drop_files(void* tag, const std::vector<std::string>& files) { fired().push_back(*(int*)tag); fired().push_back((int)files.size()); }
    static void on_drop_text(void* tag, const std::string& text) { fired().push_back(*(int*)tag); fired().push_back((int)text.size()); }
    static void on_drag_finished(void* tag, int action) { fired().push_back(*(int*)tag); fired().push_back(action); }
    static std::vector<std::string> csv(const std::string& s)
    {
        std::vector<std::string> out;
        if (s == "-")
            return out;
        size_t from = 0;
        while (from <= s.size())
        {
            const size_t to = s.find(',', from);
            out.push_back(s.substr(from, to == std::string::npos ? std::string::npos : to - from));
            if (to == std::string::npos)
                break;
            from = to + 1;
        }
        return out;
    }
    // where an `ext` or `daim` op points: `d` from the corner of a DropArea, or as it is
    Vec2 aimed(int area, float dx, float dy) const
    {
        if (area < 0 || (size_t)area >= drops.size())
            return Vec2(dx, dy);
        return Vec2(drops[(size_t)area].a->frame.x + dx, drops[(size_t)area].a->frame.y + dy);
    }
    static void on_wheel_fire(void* tag, float dx, float dy, float x, float y)
    {
        fired().push_back(*(int*)tag);
        for (float v : { dx, dy, x, y })
            fired_args().push_back(v);
    }
    // Keys: callbacks fire as 100000 + 16 * set + which; a set bit of `flip` turns what the
    // event said of `accepted` round. Shortcuts: 200000 + 2 * shortcut + which.
    struct KeySet
    {
        std::unique_ptr<KeysAttached> keys;
        int                           flip = 0;
        int                           next = 3;   // the next Keys.on<Key>Pressed
    };
    std::vector<KeySet>                           keysets;
    std::vector<std::unique_ptr<KeyNavigationAttached>> keynavs;
    std::vector<Shortcut*>                        shortcuts;
    std::vector<int>                              key_serials;
    static std::vector<KeySet>*& all_keys() { static std::vector<KeySet>* v = nullptr; return v; }
    static void on_key_fire(void* tag, KeyEvent& ev)
    {
        const int t = *(int*)tag;
        fired().push_back(t);
        fired().push_back(ev.key);
        const KeySet& s = (*all_keys())[(size_t)((t - 100000) / 16)];
        if ((s.flip >> ((t - 100000) % 16)) & 1)
            ev.accepted = !ev.accepted;
    }
    void* plain_tag(int v)
    {
        tap_tags.push_back(std::make_unique<int>(v));
        return tap_tags.back().get();
    }
    KeySet* keys_of(Item* it)
    {
        for (KeySet& s : keysets)
            if (it && it->keys == s.keys.get())
                return &s;
        return nullptr;
    }
    void* tag_for(int k)
    {
        tap_tags.push_back(std::make_unique<int>((int)(handlers.size()) * 16 + k));
        return tap_tags.back().get();
    }
    double                                        clock = 0.0;
    std::vector<std::unique_ptr<Anchors>>       anchors;
    std::vector<std::unique_ptr<AnchorMotion>>  motions;
    std::vector<uint32_t>                       stamps;
    Hash R;
    bool trace = false;

    Item* at(long long i) { return i >= 0 && (size_t)i < items.size() ? items[(size_t)i].get() : nullptr; }

    int kind_of(const Item* it) const
    {
        for (size_t i = 0; i < items.size(); ++i)
            if (items[i].get() == it)
                return kinds[i];
        return -1;
    }

    LayoutAttached& layout_of(Item* it)
    {
        if (!it->layout)
        {
            layouts.push_back(std::make_unique<LayoutAttached>());
            it->layout = layouts.back().get();
        }
        return *it->layout;
    }

    void add(Item* p, Item* k)
    {
        switch (kind_of(p))
        {
        case kItem: case kRect: case kImage: case kBorderImage: case kAnimatedImage: ((ItemContainer*)p)->add(k); break;
        case kVLayout: case kHLayout:  ((BoxLayout*)p)->add(k); break;
        case kGridLayout:              ((GridLayout*)p)->add(k); break;
        case kRow: case kColumn: case kFlow: case kGrid: ((Positioner*)p)->add(k); break;
        case kStack:                   ((StackLayout*)p)->add(k); break;
        default: break;
        }
    }

    // A property of the container itself, by name.
    void prop(Item* it, const std::string& name, float v)
    {
        const int  k = kind_of(it);
        const bool on = v != 0.0f;
        if (k == kVLayout || k == kHLayout)
        {
            BoxLayout& b = *(BoxLayout*)it;
            if (name == "spacing") b.spacing = v;
            else if (name == "padding") b.padding = v;
            else if (name == "left_padding") b.left_padding = v;
            else if (name == "right_padding") b.right_padding = v;
            else if (name == "top_padding") b.top_padding = v;
            else if (name == "bottom_padding") b.bottom_padding = v;
            else if (name == "rtl") b.right_to_left = on;
            else if (name == "clip") b.clip = on;
            else if (name == "page_len") b.page_len = v;
        }
        else if (k == kGridLayout)
        {
            GridLayout& g = *(GridLayout*)it;
            if (name == "spacing") g.spacing = v;
            else if (name == "padding") g.padding = v;
            else if (name == "row_spacing") g.row_spacing = v;
            else if (name == "columns") g.columns = (int)v;
            else if (name == "rtl") g.right_to_left = on;
            else if (name == "uniform") g.uniform = on;
            else if (name == "clip") g.clip = on;
        }
        else if (k == kRow || k == kColumn || k == kFlow || k == kGrid)
        {
            Positioner& p = *(Positioner*)it;
            if (name == "spacing") p.spacing = v;
            else if (name == "padding") p.padding = v;
            else if (name == "left_padding") p.left_padding = v;
            else if (name == "right_padding") p.right_padding = v;
            else if (name == "top_padding") p.top_padding = v;
            else if (name == "bottom_padding") p.bottom_padding = v;
            else if (name == "rtl") p.right_to_left = on;
            else if (name == "clip") p.clip = on;
            else if (k == kFlow && name == "ttb") ((Flow*)it)->top_to_bottom = on;
            else if (k == kGrid)
            {
                Grid& g = *(Grid*)it;
                if (name == "ttb") g.top_to_bottom = on;
                else if (name == "columns") g.columns = (int)v;
                else if (name == "rows") g.rows = (int)v;
                else if (name == "row_spacing") g.row_spacing = v;
                else if (name == "column_spacing") g.column_spacing = v;
                else if (name == "h_item_align") g.h_item_align = (Align)(int)v;
                else if (name == "v_item_align") g.v_item_align = (Align)(int)v;
            }
        }
        else if (k == kStack)
        {
            StackLayout& s = *(StackLayout*)it;
            if (name == "current") s.current_index = (int)v;
            else if (name == "clip") s.clip = on;
        }
    }

    Anchors& anchors_of(Item* it)
    {
        if (!it->anchors)
        {
            anchors.push_back(std::make_unique<Anchors>());
            it->anchors = anchors.back().get();
        }
        return *it->anchors;
    }

    void pass(Item* root, float w, float h, float scale, bool whole)
    {
        Ctx c;
        c.scale = scale;
        c.bounds = Rect{ 0, 0, w, h };
        Constraints con;
        con.max_w = w;
        con.max_h = h;
        root->measure(c, con);
        root->resolve_mirror(false, false);
        if (whole)
            root->arrange(c, Rect{ 0, 0, w, h });
        else
            root->arrange_to(c, Rect{ 0, 0, w, h });
    }

    void op(const std::string& name, std::istringstream& in)
    {
        auto n = [&] { long long v = 0; in >> v; return v; };
        auto f = [&] { double v = 0; in >> v; return (float)v; };
        if (name == "new")
        {
            std::string kind;
            in >> kind;
            int k = 0;
            while (k < kKindCount && kind != kKinds[k])
                ++k;
            Item* it = nullptr;
            switch (k)
            {
            case kRect:       it = new Rectangle; break;
            case kVLayout:    it = new VerticalLayout; break;
            case kHLayout:    it = new HorizontalLayout; break;
            case kGridLayout: it = new GridLayout; break;
            case kRow:        it = new Row; break;
            case kColumn:     it = new Column; break;
            case kFlow:       it = new Flow; break;
            case kGrid:       it = new Grid; break;
            case kStack:      it = new StackLayout; break;
            case kText:       it = new Text; break;
            case kRichText:   it = new RichText; break;
            case kMdText:     it = new MarkdownText; break;
            case kImage:      it = new Image; break;
            case kBorderImage: it = new BorderImage; break;
            case kAnimatedImage: it = new AnimatedImage; break;
            default:
                if (kind == "flickable" || kind == "scrollv" || kind == "scrollh")
                {
                    Flickable* fl = nullptr;
                    if (kind == "flickable")
                        fl = new Flickable;
                    else
                    {
                        ScrollView* sv = new ScrollView;
                        sv->axis = kind == "scrollv" ? Axis::Vertical : Axis::Horizontal;
                        fl = sv;
                    }
                    flicks.push_back(fl);
                    it = fl;
                }
                else if (kind == "toucharea")
                {
                    MultiPointTouchArea* m = new MultiPointTouchArea;
                    auto tag = [&](int k) -> void* {
                        drop_tags.push_back(std::make_unique<int>(500000 + 16 * (int)touches.size() + k));
                        return drop_tags.back().get();
                    };
                    m->on_pressed = &on_touch_fire;       m->pressed_ctx = tag(0);
                    m->on_touch_updated = &on_touch_fire; m->touch_updated_ctx = tag(1);
                    m->on_released = &on_touch_fire;      m->released_ctx = tag(2);
                    m->on_canceled = &on_touch_fire;      m->canceled_ctx = tag(3);
                    touches.push_back(m);
                    it = m;
                }
                else if (kind == "droparea")
                {
                    DropArea* a = new DropArea;
                    auto tag = [&](int k) -> void* {
                        drop_tags.push_back(std::make_unique<int>(300000 + 16 * (int)drops.size() + k));
                        return drop_tags.back().get();
                    };
                    a->on_entered = &on_drop_fire;          a->entered_ctx = tag(0);
                    a->on_exited = &on_fire;                a->exited_ctx = tag(1);
                    a->on_position_changed = &on_drop_fire; a->position_changed_ctx = tag(2);
                    a->on_dropped = &on_drop_fire;          a->dropped_ctx = tag(3);
                    a->on_dropped_files = &on_drop_files;   a->dropped_files_ctx = tag(4);
                    a->on_dropped_text = &on_drop_text;     a->dropped_text_ctx = tag(5);
                    drops.push_back(Drop{ a, 0 });
                    all_drops() = &drops;
                    it = a;
                }
                else if (kind == "mousearea")
                {
                    // an Item that is a MouseArea: its handlers fire as 16 * its number + which
                    MouseArea* m = new MouseArea;
                    MouseArea::MouseFn* mouse[] = { &m->on_pressed, &m->on_released, &m->on_clicked, &m->on_double_clicked, &m->on_press_and_hold, &m->on_position_changed };
                    void** mctx[] = { &m->pressed_ctx, &m->released_ctx, &m->clicked_ctx, &m->double_clicked_ctx, &m->press_and_hold_ctx, &m->position_changed_ctx };
                    for (int q = 0; q < 6; ++q)
                    {
                        *mouse[q] = &on_mouse_fire;
                        *mctx[q]  = tag_for(q);
                    }
                    m->on_entered = &on_fire;      m->entered_ctx = tag_for(6);
                    m->on_exited = &on_fire;       m->exited_ctx = tag_for(7);
                    m->on_canceled = &on_fire;     m->canceled_ctx = tag_for(8);
                    m->on_wheel = &on_wheel_fire;  m->wheel_ctx = tag_for(9);
                    m->on_target_moved = &on_fire; m->target_moved_ctx = tag_for(10);
                    Held x{ 'a', nullptr };
                    x.area = m;
                    handlers.push_back(std::move(x));
                    it = m;
                }
                else
                    it = new ItemContainer;
                k = kItem;
                break;
            }
            items.push_back(std::unique_ptr<Item>(it));
            kinds.push_back(k);
            stamps.push_back(0);
        }
        else if (name == "add") { Item* p = at(n()); Item* k = at(n()); if (p && k && !k->parent && p != k) add(p, k); }
        else if (name == "move") { Item* it = at(n()); ItemContainer* to = (ItemContainer*)at(n()); const int where = (int)n(); R.i(move_item(it, to, where)); }
        else if (name == "p")
        {
            Item* it = at(n());
            std::string field;
            in >> field;
            prop(it, field, f());
        }
        else if (name == "la")
        {
            Item* it = at(n());
            std::string field;
            in >> field;
            const float v = f();
            LayoutAttached& l = layout_of(it);
            if (field == "fill_w") l.fill_w = (int8_t)v;
            else if (field == "fill_h") l.fill_h = (int8_t)v;
            else if (field == "pref_w") l.pref_w = v;
            else if (field == "pref_h") l.pref_h = v;
            else if (field == "stretch_h") l.stretch_h = (int)v;
            else if (field == "stretch_v") l.stretch_v = (int)v;
            else if (field == "margins") l.margins = v;
            else if (field == "left_margin") l.left_margin = v;
            else if (field == "right_margin") l.right_margin = v;
            else if (field == "top_margin") l.top_margin = v;
            else if (field == "bottom_margin") l.bottom_margin = v;
            else if (field == "row") l.row = (int)v;
            else if (field == "column") l.column = (int)v;
            else if (field == "v_align") l.v_align = (Align)(int)v;
            else if (field == "along") l.along = (Align)(int)v;
            else if (field == "center") l.center = v != 0.0f;
        }
        else if (name == "size")
        {
            Item* it = at(n());
            std::string axis;
            in >> axis;
            const SizeMode m = (SizeMode)n();
            const float frac = f(), off = f();
            if (axis == "w") { it->w_mode = m; it->w_frac = frac; it->w_off = off; }
            else { it->h_mode = m; it->h_frac = frac; it->h_off = off; }
        }
        else if (name == "f")
        {
            Item* it = at(n());
            std::string field;
            in >> field;
            const float v = f();
            if (field == "x") it->x = v;
            else if (field == "y") it->y = v;
            else if (field == "z") it->z = v;
            else if (field == "min_w") it->min_w = v;
            else if (field == "max_w") it->max_w = v;
            else if (field == "min_h") it->min_h = v;
            else if (field == "max_h") it->max_h = v;
            else if (field == "implicit_w") it->implicit_w = v;
            else if (field == "implicit_h") it->implicit_h = v;
            else if (field == "stretch") it->stretch = v;
            else if (field == "opacity") it->opacity = v;
            else if (field == "rotation") it->rotation = v;
            else if (field == "scale") it->scale = v;
            else if (field == "align") it->align = (Align)(int)v;
            else if (field == "column_span") it->column_span = (int)v;
            else if (field == "row_span") it->row_span = (int)v;
        }
        else if (name == "b")
        {
            Item* any = at(n());
            std::string field;
            in >> field;
            const bool v = n() != 0;
            if (field == "visible") any->visible = v;
            else if (field == "no_layout") any->no_layout = v;
            else if (field == "mirror_children") any->mirror_children = v;
            else if (kind_of(any) == kItem || kind_of(any) == kRect || is_image(kind_of(any)))
            {
                ItemContainer* it = (ItemContainer*)any;
                if (field == "clip") it->clip = v;
                else if (field == "popup_content") it->popup_content = v;
            }
        }
        else if (name == "mirror") { Item* it = at(n()); it->mirror = (int8_t)n(); }
        else if (name == "anchor")
        {
            Item* it = at(n());
            const int edge = (int)n();
            const long long target = n();
            const AnchorLine line = (AnchorLine)n();
            Anchors& a = anchors_of(it);
            AnchorRef* const e[] = { &a.left, &a.right, &a.hcenter, &a.top, &a.bottom, &a.vcenter, &a.baseline };
            Item* t = target == -2 ? anchor_parent() : at(target);
            *e[edge] = t ? AnchorRef{ t, line } : AnchorRef{};
        }
        else if (name == "am")
        {
            Item* it = at(n());
            const int which = (int)n();
            const float v = f();
            Anchors& a = anchors_of(it);
            float* const m[] = { &a.margins, &a.left_margin, &a.right_margin, &a.top_margin, &a.bottom_margin,
                                 &a.hcenter_offset, &a.vcenter_offset, &a.baseline_offset };
            if (which < 8) *m[which] = v;
            else a.align_centered = v != 0.0f;
        }
        else if (name == "motion")
        {
            Item* it = at(n());
            Anchors& a = anchors_of(it);
            motions.push_back(std::make_unique<AnchorMotion>());
            AnchorMotion& m = *motions.back();
            m.live = n() != 0;
            m.k = f();
            m.from.x = f(); m.from.y = f(); m.from.w = f(); m.from.h = f();
            a.motion = &m;
        }
        else if (name == "t")
        {
            Item* it = at(n());
            std::string field, word;
            in >> field;
            if (!is_text(kind_of(it)))
                return;
            Text& t = *static_cast<Text*>(it);
            if (field == "text") { in >> word; t.text = unhex(word); return; }
            if (field == "family") { in >> word; t.font_family = word == "-" ? "" : word; return; }
            if (field == "color") { t.color = Color((uint32_t)n()); return; }
            if (field == "style_color") { t.style_color = Color((uint32_t)n()); return; }
            if (field == "link_color") { t.link_color = Color((uint32_t)n()); return; }
            const float v = f();
            const bool  on = v != 0.0f;
            if (field == "pixel_size") t.pixel_size = v;
            else if (field == "wrap") t.wrap = on;
            else if (field == "h_align") t.h_align = (Align)(int)v;
            else if (field == "v_align") t.v_align = (Align)(int)v;
            else if (field == "clip") t.clip = on;
            else if (field == "font_weight") t.font_weight = (int)v;
            else if (field == "font_italic") t.font_italic = on;
            else if (field == "font_bold") t.font_bold = on;
            else if (field == "font_strikeout") t.font_strikeout = on;
            else if (field == "font_underline") t.font_underline = on;
            else if (field == "capitalization") t.capitalization = (Capitalization)(int)v;
            else if (field == "letter_spacing") t.letter_spacing = v;
            else if (field == "word_spacing") t.word_spacing = v;
            else if (field == "font_size_mode") t.font_size_mode = (int)v;
            else if (field == "minimum_pixel_size") t.minimum_pixel_size = v;
            else if (field == "padding") t.padding = v;
            else if (field == "left_padding") t.left_padding = v;
            else if (field == "right_padding") t.right_padding = v;
            else if (field == "top_padding") t.top_padding = v;
            else if (field == "bottom_padding") t.bottom_padding = v;
            else if (field == "text_style") t.text_style = (TextStyle)(int)v;
            else if (field == "wrap_mode") t.wrap_mode = (font::Wrap)(int)v;
            else if (field == "elide") t.elide = (font::Elide)(int)v;
            else if (field == "maximum_line_count") t.maximum_line_count = (int)v;
            else if (field == "line_height") t.line_height = v;
            else if (field == "line_height_fixed") t.line_height_fixed = on;
        }
        else if (name == "i")
        {
            Item* it = at(n());
            std::string field, word;
            in >> field;
            if (!is_image(kind_of(it)))
                return;
            Image& im = *static_cast<Image*>(it);
            if (field == "source") { in >> word; im.set_source(word == "-" ? std::string() : unhex(word)); return; }
            if (field == "tint") { im.tint = Color((uint32_t)n()); return; }
            const float v = f();
            const bool  on = v != 0.0f;
            if (field == "fill_mode") im.fill_mode = (FillMode)(int)v;
            else if (field == "h_align") im.h_align = (Align)(int)v;
            else if (field == "v_align") im.v_align = (Align)(int)v;
            else if (field == "mirror_h") im.mirror_h = on;
            else if (field == "mirror_v") im.mirror_v = on;
            else if (field == "clip_x") im.source_clip.x = v;
            else if (field == "clip_y") im.source_clip.y = v;
            else if (field == "clip_w") im.source_clip.w = v;
            else if (field == "clip_h") im.source_clip.h = v;
            else if (field == "source_w") im.source_w = v;
            else if (field == "source_h") im.source_h = v;
            else if (field == "asynchronous") im.asynchronous = on;
            else if (field == "smooth") im.smooth = on;
            else if (field == "mipmap") { im.mipmap = on; im.mipmapper = on ? &gpu::make_mipmapped : nullptr; }
            else if (kind_of(it) == kAnimatedImage)
            {
                AnimatedImage& an = *static_cast<AnimatedImage*>(it);
                if (field == "playing") an.playing = on;
                else if (field == "paused") an.paused = on;
                else if (field == "frame") an.set_current_frame((int)v);
            }
            else if (kind_of(it) == kBorderImage)
            {
                BorderImage& b = *static_cast<BorderImage*>(it);
                if (field == "border_l") b.border_l = v;
                else if (field == "border_t") b.border_t = v;
                else if (field == "border_r") b.border_r = v;
                else if (field == "border_b") b.border_b = v;
                else if (field == "h_tile") b.h_tile = (BorderImage::TileMode)(int)v;
                else if (field == "v_tile") b.v_tile = (BorderImage::TileMode)(int)v;
            }
        }
        else if (name == "tick" || name == "settle")
        {
            // settle: ticked until no picture is still loading (the workers' own time)
            Item* root = at(n());
            Ctx c;
            for (int round = 0; round < 20000; ++round)
            {
                root->tick(c);
                bool loading = false;
                for (size_t i = 0; i < items.size(); ++i)
                    if (is_image(kinds[i]) && static_cast<Image*>(items[i].get())->status() == (int)ImageStatus::Loading)
                        loading = true;
                if (name == "tick" || !loading)
                    break;
                std::this_thread::sleep_for(std::chrono::milliseconds(1));
            }
        }
        else if (name == "atick")
        {
            // One tick at a time on the frame clock, then long enough for a worker to have
            // moved an animation's reader on: what it finds next is then the same on any
            // machine.
            Item* root = at(n());
            Ctx c;
            c.time = (double)f();
            root->tick(c);
            std::this_thread::sleep_for(std::chrono::milliseconds(25));
        }
        else if (name == "wait") std::this_thread::sleep_for(std::chrono::milliseconds(25));
        else if (name == "tap")
        {
            // a TapHandler on an item: its policy, whether onClicked wrote it, its long press
            Item* it = at(n());
            auto t = std::make_unique<TapHandler>();
            t->policy = (TapHandler::Policy)n();
            t->accept_press = n() != 0;
            t->long_press_threshold = f();
            void (**slots[4])(void*) = { &t->on_tapped, &t->on_double_tapped, &t->on_long_pressed, &t->on_pressed_changed };
            void** ctxs[4] = { &t->tap_ctx, &t->double_tapped_ctx, &t->long_pressed_ctx, &t->pressed_changed_ctx };
            for (int k = 0; k < 4; ++k)
            {
                *slots[k] = &on_fire;
                *ctxs[k]  = tag_for(k);
            }
            t->attach(*it);
            handlers.push_back(Held{ 't', std::move(t) });
        }
        else if (name == "hoverh")
        {
            Item* it = at(n());
            auto h = std::make_unique<HoverHandler>();
            h->on_hovered_changed = &on_fire;
            h->hovered_changed_ctx = tag_for(0);
            h->attach(*it);
            handlers.push_back(Held{ 'h', std::move(h) });
        }
        else if (name == "wheelh")
        {
            // a WheelHandler: vertical, whether it takes the turn, the keys it wants held
            Item* it = at(n());
            auto w = std::make_unique<WheelHandler>();
            w->vertical = n() != 0;
            w->accepts = n() != 0;
            w->accepted_modifiers = (int)n();
            w->on_wheel = &on_wheel_fire;
            w->wheel_ctx = tag_for(0);
            w->attach(*it);
            handlers.push_back(Held{ 'w', std::move(w) });
        }
        else if (name == "dragh")
        {
            // a DragHandler: its axes, its threshold (px, -1 the usual), its target (-1 none)
            Item* it = at(n());
            auto d = std::make_unique<DragHandler>();
            d->x_axis = n() != 0;
            d->y_axis = n() != 0;
            d->threshold = f();
            const long long target = n();
            d->target = target >= 0 ? at(target) : nullptr;
            d->x_min = f(); d->x_max = f();
            d->on_active_changed = &on_fire;      d->active_changed_ctx = tag_for(0);
            d->on_translation_changed = &on_fire; d->translation_changed_ctx = tag_for(1);
            d->on_target_moved = &on_fire;        d->target_moved_ctx = tag_for(2);
            d->attach(*it);
            handlers.push_back(Held{ 'd', std::move(d), (int)target });
        }
        else if (name == "focus") { Item* it = at(n()); const bool on = n() != 0; if (it) it->set_focus(on); }
        else if (name == "force") { if (Item* it = at(n())) it->force_active_focus(); }
        else if (name == "fset")
        {
            Item* it = at(n());
            std::string field;
            in >> field;
            const bool on = n() != 0;
            if (it)
            {
                if (field == "scope") it->focus_scope = on;
                else if (field == "tab") it->active_focus_on_tab = on;
                else if (field == "within") it->focus_within = on;
            }
        }
        else if (name == "keys")
        {
            // Keys on an item: after_item, and which of its handlers turn `accepted` round
            Item* it = at(n());
            KeySet s;
            s.keys = std::make_unique<KeysAttached>();
            s.keys->after_item = n() != 0;
            s.flip = (int)n();
            const int base = 100000 + (int)keysets.size() * 16;
            s.keys->on_pressed = &on_key_fire;  s.keys->pressed_ctx = plain_tag(base);
            s.keys->on_released = &on_key_fire; s.keys->released_ctx = plain_tag(base + 1);
            if (s.flip & 0x8000)
            {
                s.keys->on_override = &on_key_fire;
                s.keys->override_ctx = plain_tag(base + 2);
            }
            if (it && !it->keys)
            {
                it->keys = s.keys.get();
                keysets.push_back(std::move(s));
            }
        }
        else if (name == "keyfor")
        {
            Item* it = at(n());
            const int key = (int)n();
            if (KeySet* s = keys_of(it))
                if (s->next < 15)
                {
                    const int idx = (int)(s - keysets.data());
                    s->keys->add(key, &on_key_fire, plain_tag(100000 + idx * 16 + s->next));
                    ++s->next;
                }
        }
        else if (name == "kset")
        {
            Item* it = at(n());
            std::string field;
            in >> field;
            const long long v = n();
            if (KeySet* s = keys_of(it))
            {
                if (field == "enabled") s->keys->enabled = v != 0;
                else if (field == "forward") { if (Item* to = at(v)) s->keys->forward_to.push_back(to); }
            }
        }
        else if (name == "keynav")
        {
            // KeyNavigation: 0 left 1 right 2 up 3 down 4 tab 5 backtab 6 before_keys
            Item* it = at(n());
            const int which = (int)n();
            const long long v = n();
            if (it)
            {
                if (!it->keynav)
                {
                    keynavs.push_back(std::make_unique<KeyNavigationAttached>());
                    it->keynav = keynavs.back().get();
                }
                Item** slots[] = { &it->keynav->left, &it->keynav->right, &it->keynav->up, &it->keynav->down, &it->keynav->tab, &it->keynav->backtab };
                if (which < 6) *slots[which] = at(v);
                else it->keynav->before_keys = v != 0;
            }
        }
        else if (name == "shortcut")
        {
            // a Shortcut under an item: its sequence, application-wide or not, auto-repeat
            Item* parent = at(n());
            std::string seq;
            in >> seq;
            Shortcut* s = new Shortcut;
            for (char& ch : seq)
                if (ch == '_') ch = ' ';
            s->set_sequence_text(seq);
            s->application = n() != 0;
            s->auto_repeat = n() != 0;
            const int base = 200000 + (int)shortcuts.size() * 2;
            s->on_activated = &on_fire;             s->activated_ctx = plain_tag(base);
            s->on_activated_ambiguously = &on_fire; s->ambiguous_ctx = plain_tag(base + 1);
            shortcuts.push_back(s);
            items.emplace_back(s);
            kinds.push_back(kItem);
            stamps.push_back(0);
            if (dynamic_cast<ItemContainer*>(parent))
                add(parent, s);
        }
        else if (name == "sset")
        {
            const size_t i = (size_t)n();
            const bool on = n() != 0;
            if (i < shortcuts.size())
                shortcuts[i]->enabled = on;
        }
        else if (name == "key")
        {
            // a key: down, its code, the keys held, what it types ("-" nothing), a repeat
            const bool down = n() != 0;
            const int code = (int)n(), mods = (int)n();
            std::string text;
            in >> text;
            const bool rep = n() != 0;
            key_serials.push_back((int)input::key(down, code, mods, text == "-" ? nullptr : text.c_str(), rep, clock));
        }
        else if (name == "flset")
        {
            // a Flickable's own: the item, the field, the value
            Flickable* fl = dynamic_cast<Flickable*>(at(n()));
            std::string field;
            in >> field;
            const float v = f();
            if (fl)
            {
                if (field == "cw") fl->content_width = v;
                else if (field == "ch") fl->content_height = v;
                else if (field == "bounds") fl->bounds_behavior = (Flickable::Bounds)(int)v;
                else if (field == "direction") fl->flickable_direction = (Flickable::Direction)(int)v;
                else if (field == "interactive") fl->interactive = v != 0.0f;
                else if (field == "friction") fl->friction = v;
                else if (field == "flip") fl->flip_x = v != 0.0f;
                else if (field == "pull") fl->pull_refresh = v != 0.0f;
                else if (field == "refreshing") fl->refreshing = v != 0.0f;
                else if (field == "handoff") fl->nested_hand_off = v != 0.0f;
                else if (field == "pulltop") fl->nested_pull_top = (int)v;
                else if (field == "decel") fl->flick_deceleration = v;
                else if (field == "buttons") fl->accepted_buttons = (int)v;
                else if (field == "x") fl->set_content_x(v);
                else if (field == "y") fl->set_content_y(v);
                else if (field == "shift") fl->shift_y(v);
                else if (ScrollView* sv = dynamic_cast<ScrollView*>(fl))
                {
                    if (field == "padding") sv->padding = v;
                    else if (field == "offset") sv->set_offset(v);
                }
            }
        }
        else if (name == "bar")
        {
            // a ScrollBar on a view: vertical, an indicator or not, its policy, and the
            // plain box it is written in when it is an element of its own (-1: attached)
            Flickable* fl = dynamic_cast<Flickable*>(at(n()));
            const bool vertical = n() != 0, indicator = n() != 0;
            const int policy = (int)n();
            Item* holder = at(n());
            ScrollBar* b = indicator ? new ScrollIndicator : new ScrollBar;
            b->policy = (ScrollBar::Policy)policy;
            bars.push_back(b);
            items.emplace_back(b);
            kinds.push_back(kItem);
            stamps.push_back(0);
            if (fl)
            {
                if (holder && dynamic_cast<ItemContainer*>(holder))
                {
                    b->attach_standalone(*fl, vertical);
                    add(holder, b);
                }
                else
                    b->attach_to(*fl, vertical);
            }
        }
        else if (name == "bset")
        {
            const size_t i = (size_t)n();
            std::string field;
            in >> field;
            const float v = f();
            if (i < bars.size())
            {
                ScrollBar& b = *bars[i];
                if (field == "policy") b.policy = (ScrollBar::Policy)(int)v;
                else if (field == "interactive") b.interactive = v != 0.0f;
                else if (field == "min") b.minimum_size = v;
                else if (field == "padding") b.padding = v;
                else if (field == "linger") b.linger_ms = v;
                else if (field == "fade") b.fade_ms = v;
                else if (field == "hover") b.hover_enabled = v != 0.0f;
                else if (field == "active") b.active_override = v != 0.0f;
                else if (field == "track") b.track_color = Color::rgba(40, 80, 120, (uint8_t)v);
            }
        }
        else if (name == "tr")
        {
            // a Behavior's property: new <floats> <its tree, an animation, or -1> | bind <animation>
            // <tree> <0 its own tree's, 1 a transition's, 2 a PropertyAction's> | set <i> v.. |
            // to <i> <ms> <curve> <delay> <iterations> <direction> <holder: -2 none, -1 a hold by
            // nobody, else the animation> v.. | step <dt>
            std::string what;
            in >> what;
            if (what == "new")
            {
                const int w = (int)n();
                const int at = (int)n();
                trees.push_back(std::make_unique<AnimTree>());
                tree_widths.push_back(w);
                if (at >= 0 && (size_t)at < anis.size() && !anis[(size_t)at].held)
                {
                    trees.back()->bind(anis[(size_t)at].a.get());
                    anis[(size_t)at].held = true;   // ticked by its property, not on its own
                }
            }
            else if (what == "bind")
            {
                const size_t i = (size_t)n(), j = (size_t)n();
                const int mode = (int)n();
                if (i < anis.size() && j < trees.size())
                {
                    AnimTree* const t = trees[j].get();
                    if (auto* p = dynamic_cast<PropertyAnimation*>(anis[i].a.get()))
                    {
                        AnimProp pr{ mode == 1 ? &AnimTree::held_write_cb : &AnimTree::write_cb, &AnimTree::read_cb };
                        pr.target   = &AnimTree::target_cb;
                        pr.channels = tree_widths[j];
                        anis[i].props.assign(1, pr);
                        p->set_props(anis[i].props.data(), 1, t);
                    }
                    else if (auto* act = dynamic_cast<ActionAnimation*>(anis[i].a.get()))
                    {
                        if (mode == 2)
                        {
                            act->fn     = &AnimTree::held_jump_cb;
                            act->fn_ctx = t;
                        }
                    }
                }
            }
            else if (what == "step")
            {
                const float dt = f();
                std::string state;
                char buf[80];
                for (size_t q = 0; q < trees.size(); ++q)
                {
                    const bool moved = trees[q]->step(dt);
                    const int flags = (int)moved | (int)trees[q]->running() << 1;
                    float v[4] = {};
                    AnimTree::read_cb(trees[q].get(), v);
                    R.i(flags);
                    for (int k = 0; k < tree_widths[q]; ++k)
                        R.f(v[k]);
                    snprintf(buf, sizeof buf, " %d:%08x,%08x", flags, bits(v[0]), bits(v[1]));
                    state += buf;
                }
                if (trace)
                    fprintf(stderr, "check: flick tr |%s\n", state.c_str());
            }
            else
            {
                const size_t i = (size_t)n();
                AnimSpec spec;
                if (what == "to")
                {
                    spec.ms = f();
                    spec.easing = EasingCurve((Easing)(int)n());
                    spec.delay = f();
                    spec.iterations = (int)n();
                    spec.direction = (uint8_t)n();
                    const int holder = (int)n();
                    if (holder != -2)
                        spec = AnimSpec::hold(holder >= 0 && (size_t)holder < anis.size() ? anis[(size_t)holder].a.get() : nullptr);
                }
                float v[4] = {};
                const int w = i < trees.size() ? tree_widths[i] : 0;
                for (int q = 0; q < w; ++q)
                    v[q] = f();
                if (i < trees.size())
                {
                    if (what == "set") trees[i]->set(v, w);
                    else trees[i]->to(v, w, spec);
                }
            }
        }
        else if (name == "an")
        {
            std::string what;
            in >> what;
            all_anis() = &anis;
            if (what == "new")
            {
                std::string kind;
                in >> kind;
                Ani x;
                const int base = 600000 + 4 * (int)anis.size();
                auto tag = [&](int k) -> void* {
                    ani_tags.push_back(std::make_unique<int>(base + k));
                    return ani_tags.back().get();
                };
                if (kind == "seq") x.a.reset(new SequentialAnimation);
                else if (kind == "par") x.a.reset(new ParallelAnimation);
                else if (kind == "pause") { auto* p = new PauseAnimation; p->ms = f(); x.a.reset(p); }
                else if (kind == "action") { auto* p = new ScriptAction; p->fn = &on_ani_fire; p->fn_ctx = tag(3); x.a.reset(p); }
                else if (kind == "color") x.a.reset(new ColorAnimation);
                else if (kind == "rotation") x.a.reset(new RotationAnimation);
                else if (kind == "spring") x.a.reset(new SpringAnimation);
                else if (kind == "smoothed") x.a.reset(new SmoothedAnimation);
                else x.a.reset(new NumberAnimation);
                x.a->on_started = &on_ani_fire;  x.a->started_ctx = tag(0);
                x.a->on_stopped = &on_ani_fire;  x.a->stopped_ctx = tag(1);
                x.a->on_finished = &on_ani_fire; x.a->finished_ctx = tag(2);
                anis.push_back(std::move(x));
            }
            else if (what == "slot")
            {
                // a slot's value, and where a change of it would be going
                const int s = (int)n() & 7;
                for (int q = 0; q < 4; ++q) slots()[s][q] = f();
                for (int q = 0; q < 4; ++q) slot_aims()[s][q] = f();
            }
            else if (what == "tick")
            {
                const float dt = f();
                const bool settled = n() != 0;
                fired().clear();
                fired_args().clear();
                std::string state;
                char buf[64];
                for (Ani& x : anis)
                {
                    if (x.held)
                        continue;
                    const bool wrote = x.a->tick(dt, settled);
                    const int flags = (int)wrote | (int)x.a->running() << 1 | (int)x.a->paused() << 2 | (int)x.a->wants_frames() << 3;
                    R.i(flags);
                    R.f(x.a->duration());
                    R.f(x.a->total());
                    snprintf(buf, sizeof buf, " %x/%08x,%08x", flags, bits(x.a->duration()), bits(x.a->total()));
                    state += buf;
                }
                state += " |";
                R.i((int)fired().size());
                for (int v : fired())
                {
                    R.i(v);
                    state += " " + std::to_string(v);
                }
                for (float v : fired_args())
                    R.f(v);
                state += " |";
                for (int s = 0; s < 8; ++s)
                    for (int q = 0; q < 4; ++q)
                    {
                        R.f(slots()[s][q]);
                        snprintf(buf, sizeof buf, " %08x", bits(slots()[s][q]));
                        state += buf;
                    }
                if (trace)
                    fprintf(stderr, "check: flick an |%s\n", state.c_str());
            }
            else
            {
                const size_t i = (size_t)n();
                if (i >= anis.size())
                    return;
                Animation* a = anis[i].a.get();
                if (what == "add")
                {
                    const size_t k = (size_t)n();
                    auto* g = dynamic_cast<AnimationGroup*>(a);
                    if (g && k < anis.size() && k != i && !anis[k].held && !anis[k].a->group)
                    {
                        g->add(anis[k].a.get());
                        anis[k].held = true;
                    }
                }
                else if (what == "prop")
                {
                    // one more property it moves: the slot, whether it says where it is going, its floats
                    const int s = (int)n();
                    const bool aimed = n() != 0;
                    const int channels = (int)n();
                    if (auto* p = dynamic_cast<PropertyAnimation*>(a))
                    {
                        anis[i].props.push_back(slot_prop(s, aimed, channels));
                        p->set_props(anis[i].props.data(), (int)anis[i].props.size(), nullptr);
                    }
                }
                else if (what == "set")
                {
                    std::string field;
                    in >> field;
                    const float v = f();
                    auto* p = dynamic_cast<PropertyAnimation*>(a);
                    auto* num = dynamic_cast<NumberAnimation*>(a);
                    auto* col = dynamic_cast<ColorAnimation*>(a);
                    if (field == "loops") a->loops = (int)v;
                    else if (field == "always") a->always_run_to_end = v != 0.0f;
                    else if (field == "backward") a->start_backward = v != 0.0f;
                    else if (field == "say") anis[i].say = (int)v;
                    else if (field == "ms" && p) p->ms = v;
                    else if (field == "easing" && p) p->easing = EasingCurve((Easing)(int)v);
                    else if (auto* sp = dynamic_cast<SpringAnimation*>(a))
                    {
                        if (field == "from") { sp->from = v; sp->has_from = true; }
                        else if (field == "to") { sp->to = v; sp->has_to = true; }
                        else if (field == "spring") sp->spring = v;
                        else if (field == "damping") sp->damping = v;
                        else if (field == "mass") sp->mass = v;
                        else if (field == "epsilon") sp->epsilon = v;
                        else if (field == "modulus") sp->modulus = v;
                        else if (field == "velocity") sp->max_velocity = v;
                    }
                    else if (auto* sm = dynamic_cast<SmoothedAnimation*>(a))
                    {
                        if (field == "from") { sm->from = v; sm->has_from = true; }
                        else if (field == "to") { sm->to = v; sm->has_to = true; }
                        else if (field == "velocity") sm->velocity = v;
                        else if (field == "duration") sm->max_ms = v;
                        else if (field == "maxeasing") sm->max_easing_ms = v;
                        else if (field == "reversing") sm->reversing = (SmoothedAnimation::Reversing)(int)v;
                    }
                    else if (field == "from" && num) { num->from = v; num->has_from = true; }
                    else if (field == "to" && num) { num->to = v; num->has_to = true; }
                    else if (field == "from" && col) { col->from = Color((uint32_t)(int64_t)v); col->has_from = true; }
                    else if (field == "to" && col) { col->to = Color((uint32_t)(int64_t)v); col->has_to = true; }
                    else if (field == "dir") { if (auto* r = dynamic_cast<RotationAnimation*>(a)) r->direction = (RotationAnimation::Direction)(int)v; }
                }
                else if (what == "start") a->start();
                else if (what == "stop") a->stop();
                else if (what == "restart") a->restart();
                else if (what == "pause") a->pause();
                else if (what == "resume") a->resume();
                else if (what == "complete") a->complete();
            }
        }
        else if (name == "anim")
        {
            // values on their way: new <n floats> | set <i> v.. | to <i> <ms> <curve> <delay>
            // <iterations> <direction> v.. | frame <time> | step <dt>
            std::string what;
            in >> what;
            if (what == "new") { anims.emplace_back(); anim_widths.push_back((int)n()); }
            else if (what == "frame") set_frame_time(0.016f, (double)f());
            else if (what == "step")
            {
                const float dt = f();
                std::string state;
                char buf[80];
                for (size_t q = 0; q < anims.size(); ++q)
                {
                    const bool moved = anims[q].step(dt);
                    R.i((int)moved | (int)anims[q].running() << 1);
                    R.f(anims[q].current());
                    snprintf(buf, sizeof buf, " %d:%08x", (int)moved | (int)anims[q].running() << 1, bits(anims[q].current()));
                    state += buf;
                }
                if (trace)
                    fprintf(stderr, "check: flick anim |%s\n", state.c_str());
            }
            else
            {
                const size_t i = (size_t)n();
                AnimSpec spec;
                if (what == "to")
                {
                    spec.ms = f();
                    spec.easing = EasingCurve((Easing)(int)n());
                    spec.delay = f();
                    spec.iterations = (int)n();
                    spec.direction = (uint8_t)n();
                }
                float v[4] = {};
                const int w = i < anims.size() ? anim_widths[i] : 0;
                for (int q = 0; q < w; ++q)
                    v[q] = f();
                if (i < anims.size())
                {
                    if (what == "set") anims[i].set(v, w);
                    else anims[i].to(v, w, spec);
                }
            }
        }
        else if (name == "bi")
        {
            // a builtin: what it gives back, hashed
            std::string fn, w;
            in >> fn;
            auto st = [&] { in >> w; return w == "-" ? std::string() : unhex(w); };
            auto d  = [&] { double v = 0; in >> v; return v; };
            auto col = [&] { return Color((uint32_t)n()); };
            char kind = 'i';
            std::string os;
            int oi = 0;
            double od = 0;
            std::vector<std::string> ol;
            auto S = [&](const std::string& v) { kind = 's'; os = v; };
            auto I = [&](int v) { kind = 'i'; oi = v; };
            auto D = [&](double v) { kind = 'd'; od = v; };
            if (fn == "length") I(str_length(st()));
            else if (fn == "chars") I(str_character_count(st()));
            else if (fn == "upper") S(str_upper(st()));
            else if (fn == "lower") S(str_lower(st()));
            else if (fn == "trim") S(str_trim(st()));
            else if (fn == "trimStart") S(str_trim_start(st()));
            else if (fn == "trimEnd") S(str_trim_end(st()));
            else if (fn == "slice") { const std::string a = st(); const int x = (int)n(), y = (int)n(); S(str_slice(a, x, y)); }
            else if (fn == "substring") { const std::string a = st(); const int x = (int)n(), y = (int)n(); S(str_substring(a, x, y)); }
            else if (fn == "charAt") { const std::string a = st(); S(str_char_at(a, (int)n())); }
            else if (fn == "at") { const std::string a = st(); S(str_at(a, (int)n())); }
            else if (fn == "cpat") { const std::string a = st(); I(str_code_point_at(a, (int)n())); }
            else if (fn == "fromcp") { const int x = (int)n(), y = (int)n(), z = (int)n(); S(str_from_code_points({ x, y, z })); }
            else if (fn == "starts") { const std::string a = st(), b = st(); I(str_starts_with(a, b)); }
            else if (fn == "ends") { const std::string a = st(), b = st(); I(str_ends_with(a, b)); }
            else if (fn == "includes") { const std::string a = st(), b = st(); I(str_includes(a, b)); }
            else if (fn == "eqic") { const std::string a = st(), b = st(); I(str_equals_ignore_case(a, b)); }
            else if (fn == "cmpic") { const std::string a = st(), b = st(); I(str_compare_ignore_case(a, b)); }
            else if (fn == "arg") { const std::string a = st(), b = st(); S(str_arg(a, b)); }
            else if (fn == "indexOf") { const std::string a = st(), b = st(); I(str_index_of(a, b, (int)n())); }
            else if (fn == "lastIndexOf") { const std::string a = st(), b = st(); I(str_last_index_of(a, b, (int)n())); }
            else if (fn == "split") { const std::string a = st(), b = st(); kind = 'l'; ol = str_split(a, b, (int)n()); }
            else if (fn == "replace") { const std::string a = st(), b = st(), c2 = st(); S(str_replace(a, b, c2)); }
            else if (fn == "replaceAll") { const std::string a = st(), b = st(), c2 = st(); S(str_replace_all(a, b, c2)); }
            else if (fn == "padStart") { const std::string a = st(); const int x = (int)n(); S(str_pad_start(a, x, st())); }
            else if (fn == "padEnd") { const std::string a = st(); const int x = (int)n(); S(str_pad_end(a, x, st())); }
            else if (fn == "repeat") { const std::string a = st(); S(str_repeat(a, (int)n())); }
            else if (fn == "toFloat") { const std::string a = st(); D(str_to_float(a, (char)n())); }
            else if (fn == "isFloat") { const std::string a = st(); I(str_is_float(a, (char)n())); }
            else if (fn == "toNumber") { const std::string a = st(); D(str_to_number(a, (char)n())); }
            else if (fn == "toInt") I(str_to_int(st()));
            else if (fn == "isInt") I(str_is_int(st()));
            else if (fn == "parseInt") { const std::string a = st(); I(js_parse_int(a, (int)n())); }
            else if (fn == "parseFloat") D(js_parse_float(st()));
            else if (fn == "number") D(js_number(st()));
            else if (fn == "itos") { const int x = (int)n(), y = (int)n(); S(int_to_string(x, y)); }
            else if (fn == "urlenc") S(url_encode(st()));
            else if (fn == "urldec") S(url_decode(st()));
            else if (fn == "b64enc") S(base64_encode(st()));
            else if (fn == "b64dec") S(base64_decode(st()));
            else if (fn == "argnum") { const std::string a = st(); S(str_arg_num(a, d())); }
            else if (fn == "g6") S(format_g6(d()));
            else if (fn == "fixed") { const double v = d(); S(to_fixed(v, (int)n())); }
            else if (fn == "rgba") { const float a = f(), b = f(), c2 = f(), e = f(); I((int)rgba(a, b, c2, e).v); }
            else if (fn == "hsla") { const float a = f(), b = f(), c2 = f(), e = f(); I((int)hsla(a, b, c2, e).v); }
            else if (fn == "hsva") { const float a = f(), b = f(), c2 = f(), e = f(); I((int)hsva(a, b, c2, e).v); }
            else if (fn == "darker") { const Color a = col(); I((int)darker(a, f()).v); }
            else if (fn == "lighter") { const Color a = col(); I((int)lighter(a, f()).v); }
            else if (fn == "tint") { const Color a = col(), b = col(); I((int)tint(a, b).v); }
            else if (fn == "alpha") { const Color a = col(); I((int)alpha(a, f()).v); }
            else { const Color a = col(); D((double)color_channel(a, (int)n())); }
            auto hex = [](const std::string& v) {
                std::string o;
                char b[4];
                for (unsigned char ch : v) { snprintf(b, sizeof b, "%02x", ch); o += b; }
                return o;
            };
            auto bits_of = [](double v) { uint64_t u; memcpy(&u, &v, 8); return v != v ? 0x7FF8000000000000ull : u; };
            std::string text;
            if (kind == 's') { R.i((int)os.size()); R.bytes(os.data(), os.size()); text = "s " + hex(os); }
            else if (kind == 'i') { R.i(oi); text = "i " + std::to_string(oi); }
            else if (kind == 'd')
            {
                const uint64_t u = bits_of(od);
                R.u32((uint32_t)u); R.u32((uint32_t)(u >> 32));
                char b[32]; snprintf(b, sizeof b, "d %016llx", (unsigned long long)u); text = b;
            }
            else
            {
                R.i((int)ol.size());
                text = "l ";
                for (size_t q = 0; q < ol.size(); ++q)
                {
                    R.i((int)ol[q].size()); R.bytes(ol[q].data(), ol[q].size());
                    text += (q ? "," : "") + hex(ol[q]);
                }
            }
            if (trace)
                fprintf(stderr, "check: bi %s = %s\n", fn.c_str(), text.c_str());
        }
        else if (name == "ease")
        {
            // a curve walked from before 0 to past 1: its type, amplitude, period, overshoot,
            // how many steps, then its points
            const int type = (int)n();
            const float amp = f(), period = f(), over = f();
            const int steps = (int)n(), count = (int)n();
            std::vector<float> pts;
            for (int q = 0; q < count; ++q)
                pts.push_back(f());
            const EasingCurve curve((Easing)type, amp, period, over, pts.empty() ? nullptr : pts.data(), (uint16_t)pts.size());
            for (int q = -2; q <= steps + 2; ++q)
                R.f(ease(curve, (float)q / (float)steps));
            if (trace)
                fprintf(stderr, "check: flick ease %d %08x %08x %08x\n", type, bits(ease(curve, 0.25f)), bits(ease(curve, 0.5f)), bits(ease(curve, 0.8125f)));
        }
        else if (name == "tset")
        {
            const size_t i = (size_t)n();
            std::string field;
            in >> field;
            const int v = (int)n();
            if (i < touches.size())
            {
                if (field == "mouse") touches[i]->mouse_enabled = v != 0;
                else if (field == "max") touches[i]->maximum_touch_points = v;
            }
        }
        else if (name == "dattach")
        {
            Item* it = at(n());
            const float hx = f(), hy = f();
            const int type = (int)n(), supported = (int)n(), proposed = (int)n();
            std::string ks;
            in >> ks;
            if (it && !it->drag)
            {
                drop_tags.push_back(std::make_unique<int>(400000 + (int)drags.size()));
                drags.push_back(std::make_unique<DragAttached>());
                DragAttached& d = *drags.back();
                d.hot_x = hx; d.hot_y = hy;
                d.drag_type = type;
                d.supported_actions = supported;
                d.proposed_action = proposed;
                d.keys = csv(ks);
                d.on_drag_finished = &on_drag_finished;
                d.drag_finished_ctx = drop_tags.back().get();
                if (type == 1)
                {
                    d.mime_data["text/plain"] = "hello";
                    d.urls.push_back("file:///C:/a%20b.txt");
                }
                it->drag = &d;
            }
        }
        else if (name == "daim")
        {
            // the hot spot put where it is held `d` from a DropArea's corner
            Item* it = at(n());
            const int area = (int)n();
            const float dx = f(), dy = f();
            if (it && it->drag)
            {
                const Vec2 to = aimed(area, dx, dy);
                it->drag->hot_x = to.x - it->frame.x;
                it->drag->hot_y = to.y - it->frame.y;
            }
        }
        else if (name == "dactive") { Item* it = at(n()); const bool on = n() != 0; if (it && it->drag) drag_set_active(*it, *it->drag, on); }
        else if (name == "ddrop") { Item* it = at(n()); if (it && it->drag) drag_drop(*it, *it->drag); }
        else if (name == "dcancel") { Item* it = at(n()); if (it && it->drag) drag_cancel(*it, *it->drag); }
        else if (name == "dropset")
        {
            const size_t i = (size_t)n();
            std::string field, v;
            in >> field >> v;
            if (i < drops.size())
            {
                if (field == "keys") drops[i].a->accept_keys = csv(v);
                else if (field == "say") drops[i].say = atoi(v.c_str());
            }
        }
        else if (name == "ext")
        {
            std::string what;
            in >> what;
            if (what == "leave") external_drag_leave();
            else if (what == "actions") { const int supported = (int)n(), mods = (int)n(); external_drag_actions(supported, mods); }
            else
            {
                const int area = (int)n();
                const float dx = f(), dy = f();
                const Vec2 to = aimed(area, dx, dy);
                if (what == "enter") external_drag_enter(to);
                else if (what == "move") external_drag_move(to);
                else if (what == "over")
                {
                    const bool takes = external_drag_over(to);
                    R.i((int)takes);
                    R.i(external_drag_action());
                    if (trace)
                        fprintf(stderr, "check: flick over %d %d\n", (int)takes, external_drag_action());
                }
                else if (what == "drop")
                {
                    const int nfiles = (int)n();
                    std::string text;
                    in >> text;
                    std::vector<std::string> files;
                    for (int q = 0; q < nfiles; ++q)
                        files.push_back("C:/file" + std::to_string(q));
                    const bool took = external_drag_drop(to, files, text == "-" ? std::string() : text);
                    R.i((int)took);
                    R.i(external_drag_action());
                    if (trace)
                        fprintf(stderr, "check: flick drop %d %d\n", (int)took, external_drag_action());
                }
            }
        }
        else if (name == "pullmode") pull_mode() = (int)n();
        else if (name == "ftick")
        {
            // one tick of the tree on a frame's clock, then how every Flickable stands
            Item* root = at(n());
            Ctx c;
            c.bounds.w = f(); c.bounds.h = f(); c.scale = f(); c.dt = f(); c.time = (double)f();
            c.dl = &dl;
            fired().clear();
            fired_args().clear();
            root->tick(c);
            std::string state;
            char buf[200];
            for (const Drop& d : drops)
            {
                const int flags = (int)d.a->contains_drag() | (int)d.a->refused() << 1;
                R.i(flags);
                R.i(d.a->verdict());
                R.i(d.a->supported_actions());
                R.i(d.a->proposed_action());
                snprintf(buf, sizeof buf, " d%x:%d,%d,%d", flags, d.a->verdict(), d.a->supported_actions(), d.a->proposed_action());
                state += buf;
            }
            if (!drops.empty() || !drags.empty())
            {
                const Vec2 held = drag_position();
                R.i((int)drag_active() | (int)external_drag_active() << 1);
                R.f(held.x);
                R.f(held.y);
                R.i((int)fired().size());
                snprintf(buf, sizeof buf, " D%d@%08x,%08x |", (int)drag_active() | (int)external_drag_active() << 1, bits(held.x), bits(held.y));
                state += buf;
                for (int v : fired())
                {
                    R.i(v);
                    state += " " + std::to_string(v);
                }
                for (float v : fired_args())
                {
                    R.f(v);
                    snprintf(buf, sizeof buf, " %08x", bits(v));
                    state += buf;
                }
            }
            for (const Flickable* fl : flicks)
            {
                const int flags = (int)fl->moving_h() | (int)fl->moving_v() << 1 | (int)fl->flicking_h() << 2 | (int)fl->flicking_v() << 3 |
                                  (int)fl->dragging_h() << 4 | (int)fl->dragging_v() << 5 | (int)fl->at_x_beginning() << 6 | (int)fl->at_x_end() << 7 |
                                  (int)fl->at_y_beginning() << 8 | (int)fl->at_y_end() << 9 | (int)fl->can_flick_h() << 10 | (int)fl->can_flick_v() << 11;
                const float v[] = { fl->content_x(), fl->content_y(), fl->horizontal_velocity(), fl->vertical_velocity(), fl->scroll_serial(),
                                    fl->content_size().w, fl->content_size().h, fl->viewport().x, fl->viewport().y, fl->viewport().w, fl->viewport().h,
                                    fl->pull_px(), fl->pull_spin(), fl->visible_x_position(), fl->visible_width_ratio(), fl->visible_y_position(),
                                    fl->visible_height_ratio() };
                R.i(flags);
                R.i(fl->refresh_count());
                for (float q : v)
                    R.f(q);
                snprintf(buf, sizeof buf, " f%03x/%d@%08x,%08x v%08x,%08x s%08x c%08x,%08x p%08x", flags, fl->refresh_count(), bits(v[0]), bits(v[1]), bits(v[2]), bits(v[3]), bits(v[4]), bits(v[5]), bits(v[6]), bits(v[11]));
                state += buf;
            }
            for (const ScrollBar* b : bars)
            {
                const int flags = (int)b->active() | (int)b->pressed() << 1 | (int)b->hovered() << 2 | (int)b->vertical() << 3;
                const float v[] = { b->shown(), b->size(), b->position(), b->frame.x, b->frame.y, b->frame.w, b->frame.h };
                R.i(flags);
                for (float q : v)
                    R.f(q);
                snprintf(buf, sizeof buf, " b%x:%08x,%08x,%08x@%08x,%08x,%08x,%08x", flags, bits(v[0]), bits(v[1]), bits(v[2]), bits(v[3]), bits(v[4]), bits(v[5]), bits(v[6]));
                state += buf;
            }
            if (trace)
                fprintf(stderr, "check: flick |%s\n", state.c_str());
        }
        else if (name == "awheel")
        {
            // a wheel aimed at the middle of an item
            Item* it = at(n());
            const float dx = f(), dy = f();
            const double t = (double)f();
            if (it)
                input::wheel(it->frame.x + it->frame.w * 0.5f, it->frame.y + it->frame.h * 0.5f, dx, dy, t);
        }
        else if (name == "pinchh")
        {
            // a PinchHandler: its point counts, its target (-1 none), its scale limits
            Item* it = at(n());
            auto p = std::make_unique<PinchHandler>();
            p->minimum_point_count = (int)n();
            p->maximum_point_count = (int)n();
            const long long target = n();
            p->target = target >= 0 ? at(target) : nullptr;
            p->minimum_scale = f(); p->maximum_scale = f();
            p->minimum_rotation = f(); p->maximum_rotation = f();
            p->on_active_changed = &on_fire; p->active_changed_ctx = tag_for(0);
            p->on_updated = &on_fire;        p->updated_ctx = tag_for(1);
            p->on_target_moved = &on_fire;   p->target_moved_ctx = tag_for(2);
            p->attach(*it);
            handlers.push_back(Held{ 'p', std::move(p), (int)target });
        }
        else if (name == "aset")
        {
            // a MouseArea's own: the item, the field, the value
            Item* it = at(n());
            std::string field;
            in >> field;
            const float v = f();
            for (Held& x : handlers)
            {
                if (x.area != it || !it)
                    continue;
                MouseArea& m = *x.area;
                if (field == "hover") m.hover_enabled = v != 0.0f;
                else if (field == "buttons") m.accepted_buttons = (uint8_t)v;
                else if (field == "prevent") m.prevent_stealing = v != 0.0f;
                else if (field == "keep") m.keep_axis = (int)v;
                else if (field == "propagate") m.propagate_composed_events = v != 0.0f;
                else if (field == "hold") m.press_and_hold_interval = v;
                else if (field == "target") { m.drag_target = v >= 0.0f ? at((long long)v) : nullptr; x.target = (int)v; }
                else if (field == "axis") m.drag_axis = (int)v;
                else if (field == "minx") m.drag_min_x = v;
                else if (field == "maxx") m.drag_max_x = v;
                else if (field == "threshold") m.drag_threshold_px = v;
                else if (field == "smoothed") m.drag_smoothed = v != 0.0f;
                else if (field == "filter") m.drag_filter_children() = v != 0.0f;
                else if (field == "cursor") m.cursor_shape = (int)v;
                else if (field == "refuse") x.refuse = (int)v;
            }
        }
        else if (name == "hset")
        {
            const size_t i = (size_t)n();
            std::string field;
            in >> field;
            const float v = f();
            if (i < handlers.size() && handlers[i].h)
            {
                PointerHandler& h = *handlers[i].h;
                if (field == "enabled") h.enabled = v != 0.0f;
                else if (field == "margin") h.margin = v;
                else if (field == "cursor") h.cursor_shape = (int)v;
            }
        }
        else if (name == "press" || name == "mpress") { const int id = (int)n(); const float x = f(), y = f(); input::press(id, x, y, (double)f(), name[0] == 'm' ? PointerDevice::Mouse : PointerDevice::Touch); }
        else if (name == "pmove" || name == "mmove") { const int id = (int)n(); const float x = f(), y = f(); input::move(id, x, y, (double)f(), name[0] == 'm' ? PointerDevice::Mouse : PointerDevice::Touch); }
        else if (name == "prelease" || name == "mrelease") { const int id = (int)n(); const float x = f(), y = f(); input::release(id, x, y, (double)f(), name[0] == 'm' ? PointerDevice::Mouse : PointerDevice::Touch); }
        else if (name == "apress" || name == "amove" || name == "arelease")
        {
            // the same, aimed: at the middle of an item's frame, plus an offset
            const int id = (int)n();
            Item* it = at(n());
            const float dx = f(), dy = f();
            const double t = (double)f();
            const float x = (it ? it->frame.x + it->frame.w * 0.5f : 0.0f) + dx, y = (it ? it->frame.y + it->frame.h * 0.5f : 0.0f) + dy;
            const PointerDevice dev = id == 2 ? PointerDevice::Mouse : PointerDevice::Touch;
            if (name == "apress") input::press(id, x, y, t, dev);
            else if (name == "amove") input::move(id, x, y, t, dev);
            else input::release(id, x, y, t, dev);
        }
        else if (name == "pcancel") input::cancel((double)f());
        else if (name == "hover") { const float x = f(), y = f(); input::hover(x, y, (double)f()); }
        else if (name == "leave") input::leave((double)f());
        else if (name == "mods") input::set_held_modifiers((int)n());
        else if (name == "wheel") { const float x = f(), y = f(), dx = f(), dy = f(); input::wheel(x, y, dx, dy, (double)f()); }
        else if (name == "route")
        {
            // the events pushed since the last one, through the tree: what fired, in order,
            // and how each handler stands
            Item* root = at(n());
            Ctx c;
            c.bounds.w = f(); c.bounds.h = f(); c.scale = f(); c.time = (double)f();
            fired().clear();
            fired_args().clear();
            all() = &handlers;
            all_keys() = &keysets;
            input::begin_frame(c);
            run_frame_tasks();   // the top of a frame: an Automatic drag goes out
            route_input(c, *root);
            // how the keys fared, and where the focus is
            std::string keys_said;
            for (const input::KeyResult& kr : input::key_results())
            {
                R.i(kr.key);
                R.i((int)kr.press | (int)kr.accepted << 1);
                keys_said += kr.accepted ? (kr.press ? " K" : " k") : (kr.press ? " N" : " n");
            }
            const Item* active = focus::active(*root);
            int active_at = -1;
            for (size_t q = 0; q < items.size(); ++q)
            {
                if (items[q].get() == active)
                    active_at = (int)q;
                R.i((int)items[q]->has_focus() | (int)items[q]->active_focus() << 1);
            }
            R.i(active_at);
            R.i((int)input::wants_keys());
            R.i(focus_arrival());
            input::end_frame();
            if (trace)
                fprintf(stderr, "check: keys%s | active %d wants %d arrival %d\n", keys_said.c_str(), active_at, (int)input::wants_keys(), focus_arrival());
            R.i((int)fired().size());
            for (int v : fired())
                R.i(v);
            for (float v : fired_args())
                R.f(v);
            R.i(input::cursor_shape());
            std::string state;
            char buf[160];
            for (const Held& x : handlers)
            {
                if (x.kind == 't')
                {
                    const TapHandler& t = static_cast<const TapHandler&>(*x.h);
                    R.i(t.pressed());
                    R.i(t.tap_count());
                    snprintf(buf, sizeof buf, " t%d/%d", (int)t.pressed(), t.tap_count());
                }
                else if (x.kind == 'h')
                {
                    const HoverHandler& h = static_cast<const HoverHandler&>(*x.h);
                    R.i(h.hovered());
                    R.f(h.point_x()); R.f(h.point_y());
                    snprintf(buf, sizeof buf, " h%d@%08x,%08x", (int)h.hovered(), bits(h.point_x()), bits(h.point_y()));
                }
                else if (x.kind == 'a')
                {
                    const MouseArea& m = *x.area;
                    const int flags = (int)m.pressed() | (int)m.contains_mouse() << 1 | (int)m.hovered() << 2 | (int)m.contains_press() << 3 |
                                      (int)m.drag_active() << 4 | (int)m.accepted << 5;
                    R.i(flags);
                    R.i(m.pressed_buttons());
                    const float v[] = { m.mouse_x(), m.mouse_y(), m.velocity_x(), m.velocity_y(),
                                        x.target >= 0 ? at(x.target)->x : 0.0f, x.target >= 0 ? at(x.target)->y : 0.0f };
                    for (float q : v)
                        R.f(q);
                    snprintf(buf, sizeof buf, " a%02x/%d@%08x,%08x:%08x,%08x:%08x,%08x", flags, m.pressed_buttons(), bits(v[0]), bits(v[1]), bits(v[2]), bits(v[3]), bits(v[4]), bits(v[5]));
                }
                else if (x.kind == 'p')
                {
                    const PinchHandler& q = static_cast<const PinchHandler&>(*x.h);
                    const Item* t = x.target >= 0 ? at(x.target) : nullptr;
                    R.i(q.active());
                    R.i(q.point_count());
                    const float v[] = { q.scale(), q.active_scale(), q.rotation(), q.active_rotation(), q.translation_x(), q.translation_y(),
                                        q.centroid_x(), q.centroid_y(), t ? t->x : 0.0f, t ? t->y : 0.0f, t ? t->scale : 0.0f, t ? t->rotation : 0.0f };
                    for (float w : v)
                        R.f(w);
                    snprintf(buf, sizeof buf, " p%d/%d:%08x,%08x:%08x,%08x:%08x,%08x:%08x,%08x", (int)q.active(), q.point_count(), bits(v[0]), bits(v[2]), bits(v[4]), bits(v[5]), bits(v[8]), bits(v[9]), bits(v[10]), bits(v[11]));
                }
                else if (x.kind == 'w')
                {
                    const WheelHandler& w = static_cast<const WheelHandler&>(*x.h);
                    R.f(w.rotation());
                    snprintf(buf, sizeof buf, " w%08x", bits(w.rotation()));
                }
                else
                {
                    const DragHandler& d = static_cast<const DragHandler&>(*x.h);
                    R.i(d.active());
                    const float v[] = { d.translation_x(), d.translation_y(), d.active_translation_x(), d.active_translation_y(),
                                        d.centroid_x(), d.centroid_y(), d.press_x(), d.press_y(), d.velocity_x(), d.velocity_y(),
                                        x.target >= 0 ? at(x.target)->x : 0.0f, x.target >= 0 ? at(x.target)->y : 0.0f };
                    for (float q : v)
                        R.f(q);
                    snprintf(buf, sizeof buf, " d%d:%08x,%08x:%08x,%08x:%08x,%08x:%08x,%08x", (int)d.active(), bits(v[0]), bits(v[1]), bits(v[4]), bits(v[5]), bits(v[8]), bits(v[9]), bits(v[10]), bits(v[11]));
                }
                state += buf;
            }
            if (trace)
            {
                fprintf(stderr, "check: fired");
                for (int v : fired())
                    fprintf(stderr, " %d", v);
                for (float v : fired_args())
                    fprintf(stderr, " %08x", bits(v));
                fprintf(stderr, " | cursor %d |%s\n", input::cursor_shape(), state.c_str());
            }
        }
        else if (name == "budget") set_image_cache_budget((size_t)n());
        else if (name == "cache")
        {
            R.u32((uint32_t)image_cache_bytes());
            R.i(image_cache_pictures());
            if (trace)
                fprintf(stderr, "check: cache %zu bytes %d pictures\n", image_cache_bytes(), image_cache_pictures());
        }
        else if (name == "link")
        {
            Item* it = at(n());
            const float x = f(), y = f();
            if (!is_text(kind_of(it)))
                return;
            const std::string l = static_cast<Text*>(it)->link_at(x, y);
            R.i((int)l.size());
            R.bytes(l.data(), l.size());
            if (trace)
                fprintf(stderr, "check: link '%s'\n", l.c_str());
        }
        else if (name == "c")
        {
            Item* target = at(n());
            if (is_text(kind_of(target)))
                return;
            Panel& p = *static_cast<Panel*>(target);
            std::string field;
            in >> field;
            if (field == "color") p.color = Color((uint32_t)n());
            else if (field == "border_color") p.border_color = Color((uint32_t)n());
            else
            {
                const float v = f();
                if (field == "radius") p.radius = v;
                else if (field == "border") p.border = v;
                else if (field == "border_aligned") p.border_aligned = v != 0.0f;
                else if (field == "radius_tl") p.radius_tl = v;
                else if (field == "radius_tr") p.radius_tr = v;
                else if (field == "radius_br") p.radius_br = v;
                else if (field == "radius_bl") p.radius_bl = v;
                else if (field == "border_l") p.border_l = v;
                else if (field == "border_t") p.border_t = v;
                else if (field == "border_r") p.border_r = v;
                else if (field == "border_b") p.border_b = v;
            }
        }
        else if (name == "grad")
        {
            Item* target = at(n());
            if (is_text(kind_of(target)))
                return;
            Panel& p = *static_cast<Panel*>(target);
            const float angle = f();
            const int count = (int)n();
            if (count <= 0) { p.gradient = nullptr; return; }
            gradients.push_back(std::make_unique<GradientDef>());
            GradientDef& g = *gradients.back();
            g.angle = angle;
            for (int i = 0; i < count; ++i)
            {
                stops.push_back(std::make_unique<GradientStopDef>());
                stops.back()->at = f();
                stops.back()->color = Color((uint32_t)n());
                g.stops.push_back(stops.back().get());
            }
            p.gradient = &g;
        }
        else if (name == "origin") { Item* it = at(n()); it->transform_origin = (TransformOrigin)n(); }
        else if (name == "xf")
        {
            Item* it = at(n());
            std::string kind;
            in >> kind;
            if (kind == "clear") { it->transform = nullptr; return; }
            if (!it->transform)
            {
                lists.push_back(std::make_unique<TransformList>());
                it->transform = lists.back().get();
            }
            steps.push_back(std::make_unique<TransformStep>());
            TransformStep& s = *steps.back();
            if (kind == "rot") { s.kind = TransformStep::Kind::Rotation; s.ox = f(); s.oy = f(); s.angle = f(); s.axis.z = f(); }
            else if (kind == "scale") { s.kind = TransformStep::Kind::Scale; s.ox = f(); s.oy = f(); s.sx = f(); s.sy = f(); }
            else { s.kind = TransformStep::Kind::Translate; s.dx = f(); s.dy = f(); }
            it->transform->steps.push_back(&s);
        }
        else if (name == "static")
        {
            Item* it = at(n());
            if (!it->paint_cache)
            {
                caches.push_back(std::make_unique<PaintCache>());
                it->paint_cache = caches.back().get();
            }
        }
        else if (name == "repaint_all") repaint_all();
        else if (name == "invalidate") invalidate_paint_caches();
        else if (name == "paint_caching") set_paint_caching(n() != 0);
        else if (name == "dynamic") set_dynamic_paint_caching(n() != 0);
        else if (name == "paint_check") set_paint_check(n() != 0);
        else if (name == "render")
        {
            Item* root = at(n());
            const float w = f(), h = f(), s = f();
            Ctx c;
            c.scale = s;
            c.bounds = Rect{ 0, 0, w, h };
            c.dl = &dl;
            clock += 0.016;
            set_frame_time(0.016f, clock);
            font::set_frame_scale(s);
            dl.begin(ClipRect{ 0, 0, w, h });
            clear_paint_mismatches();
            root->render(c);
            for (const DrawVert& v : dl.vertices())
            {
                R.f(v.pos.x); R.f(v.pos.y); R.f(v.uv.x); R.f(v.uv.y); R.u32(v.col);
            }
            for (DrawIdx i : dl.indices())
                R.u32(i);
            for (const DrawCmd& k : dl.commands())
            {
                R.f(k.clip.x0); R.f(k.clip.y0); R.f(k.clip.x1); R.f(k.clip.y1);
                R.u32(k.tex); R.u32(k.idx_offset); R.u32(k.elem_count);
            }
            const PaintCacheCounters pc = paint_cache_counters();
            R.u32((uint32_t)pc.replayed); R.u32((uint32_t)pc.recorded); R.u32((uint32_t)pc.culled);
            R.u32((uint32_t)pc.miss_stamp); R.u32((uint32_t)pc.miss_context); R.u32((uint32_t)pc.miss_watch);
            R.u32((uint32_t)pc.epochs);
            R.i((int)paint_mismatches().size());
            if (trace && getenv("UI_VERTS"))
            {
                // as bits: the two runtimes print a float differently
                for (const DrawVert& v : dl.vertices())
                {
                    uint32_t b[4];
                    memcpy(b, &v.pos.x, 4); memcpy(b + 1, &v.pos.y, 4); memcpy(b + 2, &v.uv.x, 4); memcpy(b + 3, &v.uv.y, 4);
                    fprintf(stderr, "v %08x %08x %08x %08x %08x  (%g %g)\n", b[0], b[1], b[2], b[3], v.col, v.pos.x, v.pos.y);
                }
                for (const DrawCmd& k : dl.commands())
                {
                    uint32_t b[4];
                    memcpy(b, &k.clip.x0, 4); memcpy(b + 1, &k.clip.y0, 4); memcpy(b + 2, &k.clip.x1, 4); memcpy(b + 3, &k.clip.y1, 4);
                    fprintf(stderr, "cmd clip %08x %08x %08x %08x tex %u at %u count %u\n", b[0], b[1], b[2], b[3], k.tex, k.idx_offset, k.elem_count);
                }
            }
            if (trace)
                fprintf(stderr, "render: hash %016llx\n", (unsigned long long)R.h);
            if (trace)
                fprintf(stderr, "render: %zu vertices %zu indices %zu commands | replayed %llu recorded %llu culled %llu miss %llu %llu %llu | bad %zu\n",
                        dl.vertices().size(), dl.indices().size(), dl.commands().size(), pc.replayed, pc.recorded, pc.culled,
                        pc.miss_stamp, pc.miss_context, pc.miss_watch, paint_mismatches().size());
        }
        else if (name == "relayout") relayout(at(n()));
        else if (name == "rearrange") rearrange(at(n()));
        else if (name == "repaint") repaint(at(n()));
        else if (name == "relayout_all") relayout_all();
        else if (name == "incremental") set_incremental_layout(n() != 0);
        else if (name == "layout" || name == "arrange")
        {
            Item* root = at(n());
            const float w = f(), h = f(), s = f();
            pass(root, w, h, s, name == "arrange");
        }
        else if (name == "check")
        {
            Item* root = at(n());
            const float w = f(), h = f(), s = f();
            clear_layout_mismatches();
            layout_check_begin();
            pass(root, w, h, s, false);
            layout_check_end();
            R.i((int)layout_mismatches().size());
            if (trace)
                fprintf(stderr, "check: %d mismatches\n", (int)layout_mismatches().size());
        }
        else if (name == "implicit")
        {
            Item* it = at(n());
            Ctx c;
            const Size s = it->implicit_size(c);
            R.f(s.w); R.f(s.h);
        }
        else if (name == "dump")
        {
            for (size_t i = 0; i < items.size(); ++i)
            {
                const Item& it = *items[i];
                R.f(it.frame.x); R.f(it.frame.y); R.f(it.frame.w); R.f(it.frame.h);
                R.f(it.measured().w); R.f(it.measured().h);
                R.i(it.mirrored());
                R.i(it.layout_marked());
                R.f(it.baseline());
                if (is_image(kinds[i]))
                {
                    Image& im = *static_cast<Image*>(items[i].get());
                    R.i(im.status()); R.f(im.natural_width()); R.f(im.natural_height());
                    R.f(im.painted_width()); R.f(im.painted_height());
                    if (kinds[i] == kAnimatedImage)
                    {
                        AnimatedImage& an = static_cast<AnimatedImage&>(im);
                        R.i(an.frame_count()); R.i(an.current_frame());
                        if (trace)
                            fprintf(stderr, "check: animation %zu frames %d at %d\n", i, an.frame_count(), an.current_frame());
                    }
                    if (trace)
                        fprintf(stderr, "check: image %zu status %d natural %g %g\n", i, im.status(), im.natural_width(), im.natural_height());
                }
                if (is_text(kinds[i]))
                {
                    const Text& t = static_cast<const Text&>(it);
                    R.f(t.content_width()); R.f(t.content_height()); R.i(t.line_count()); R.i(t.truncated());
                    if (trace)
                        fprintf(stderr, "check: text %zu lines %d truncated %d\n", i, t.line_count(), (int)t.truncated());
                }
                // whether anything marked its drawing since the last dump
                R.i(it.paint_stamp_ != stamps[i]);
                if (trace)
                    fprintf(stderr, "%zu: %g %g %g %g | %g %g | m%d d%d p%d\n", i, it.frame.x, it.frame.y, it.frame.w, it.frame.h,
                            it.measured().w, it.measured().h, (int)it.mirrored(), (int)it.layout_marked(), (int)(it.paint_stamp_ != stamps[i]));
                stamps[i] = it.paint_stamp_;
            }
            if (trace)
                fprintf(stderr, "check: dump hash %016llx\n", (unsigned long long)R.h);
        }
        else
        {
            fprintf(stderr, "unknown op %s\n", name.c_str());
            exit(2);
        }
    }
};

} // namespace

int main()
{
    add_image_provider("probe", &probe_pixels);
    add_image_sized_provider("sized", &probe_sized);
    // The faces a Text draws with, the same files in the Rust runner.
    {
        std::string dir = getenv("WINDIR") ? getenv("WINDIR") : "C:\\Windows";
        dir += "\\Fonts\\";
        font::Face* regular = font::load_file((dir + "arial.ttf").c_str());
        font::register_face("Arial", 400, false, regular);
        font::register_face("Arial", 700, false, font::load_file((dir + "arialbd.ttf").c_str()));
        font::register_face("Arial", 400, true, font::load_file((dir + "ariali.ttf").c_str()));
        font::register_face("Georgia", 400, false, font::load_file((dir + "georgia.ttf").c_str()));
        font::set_default(regular, 16.0f);
        font::set_default_family("Arial");
    }
    std::string path;
    while (std::getline(std::cin, path))
    {
        if (!path.empty() && path.back() == '\r')
            path.pop_back();
        if (path.size() >= 3 && (unsigned char)path[0] == 0xEF)
            path = path.substr(3);
        if (path.empty())
            continue;
        std::ifstream file(path);
        if (!file)
        {
            printf("%s unreadable\n", path.c_str());
            continue;
        }
        // a fresh state a script: the layout's switches too
        set_incremental_layout(true);
        set_paint_caching(true);
        set_dynamic_paint_caching(true);
        set_paint_check(false);
        clear_paint_mismatches();
        reset_paint_cache_counters();
        input::reset();   // no point left down by the script before
        {
            // ...nor its mouse: the session's hovering position and cursor are the process's
            // ...nor its keys: which of two ambiguous Shortcuts is next, a Back half taken,
            // how the focus last arrived -- all the process's too
            Ctx none;
            ItemContainer nothing;
            Shortcut one, two;
            one.set_sequence_text("Ctrl+Alt+F12");
            two.set_sequence_text("Ctrl+Alt+F12");
            nothing.add(&one);
            nothing.add(&two);
            pull::set_look_source(&Run::pull_source);
            Run::pull_mode() = 0;
            // ...nor another app's drag: where it is, what it allows, a drop still to land
            {
                DropArea flush;
                flush.visible = false;
                external_drag_leave();
                external_drag_actions(CopyAction | MoveAction | LinkAction, 0);
                flush.tick(none);
                external_drag_over(Vec2(-1.0e9f, -1.0e9f));
            }
            input::leave(0.0);
            input::set_held_modifiers(0);
            input::key(true, keys::Key_F12, keys::ControlModifier | keys::AltModifier, nullptr, false, 0.0);
            input::key(false, keys::Key_F12, keys::ControlModifier | keys::AltModifier, nullptr, false, 0.0);
            input::key(true, keys::Key_Escape, 0, nullptr, false, 0.0);
            input::key(false, keys::Key_Escape, 0, nullptr, false, 0.0);
            input::begin_frame(none);
            route_input(none, nothing);
            input::end_frame();
            nothing.set_focus(true);
            nothing.set_focus(false);
        }
        set_image_cache_budget((size_t)64 << 20);
        Run* r = new Run;
        r->trace = getenv("UI_DETAIL") != nullptr;
        std::string line;
        while (std::getline(file, line))
        {
            std::istringstream ls(line);
            std::string name;
            if (!(ls >> name) || name[0] == '#')
                continue;
            if (r->trace)
                fprintf(stderr, "> %s\n", line.c_str());
            r->op(name, ls);
        }
        printf("%s R %llu:%016llx\n", path.c_str(), (unsigned long long)r->R.n, (unsigned long long)r->R.h);
        fflush(stdout);
        delete r;
    }
    return 0;
}
