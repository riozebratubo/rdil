// The font ops of draw_run.cpp (included inside struct Run): dil_font.cpp's faces, registry,
// metrics, layout, drawing, hit-testing and atlas. The Rust twin is the `font_op` of
// crates/rdil-render/examples/draw_run.rs; gen_fonts.py writes the scripts. Text and
// family names come as hex ("-" is empty), a face as its number in the script's f_load
// order (0 is none).

std::vector<font::Face*> faces = std::vector<font::Face*>(1, nullptr);
font::Style              fst;
std::vector<font::Span>  fspans;
std::string              ftext;
std::u32string           fcps;
font::Layout             flay;
font::EditLine           fedit;
std::string              flang, fhlang;   // what fst.lang / hyph_lang point at

std::string hex()
{
    std::string s;
    *in >> s;
    std::string out;
    if (s == "-")
        return out;
    for (size_t i = 0; i + 1 < s.size(); i += 2)
        out += (char)strtol(s.substr(i, 2).c_str(), nullptr, 16);
    return out;
}
font::Face* face()
{
    const size_t i = (size_t)n();
    return i < faces.size() ? faces[i] : nullptr;
}
void rstr(const std::string& s) { R.i((int)s.size()); R.bytes(s.data(), s.size()); }
void rface(font::Face* f) { R.u32(font::detail::face_id(f)); }
void rlayout(const font::Layout& l)
{
    R.i((int)l.lines.size());
    for (const font::Line& ln : l.lines)
    {
        R.u64(ln.from); R.u64(ln.to); R.u64(ln.from2); R.u64(ln.to2);
        R.f(ln.width); R.i(ln.ellipsis); R.i(ln.hyphen); R.i(ln.cx);
        R.f(ln.top); R.f(ln.base); R.f(ln.h);
        R.i(ln.rtl); R.u32(ln.g_from); R.u32(ln.g_to); R.u32(ln.c_from); R.u32(ln.c_to);
    }
    R.f(l.w); R.f(l.h); R.i(l.truncated);
    // what the complex lines are made of
    R.i((int)l.glyphs.size());
    for (const font::PlacedGlyph& g : l.glyphs)
    {
        rface(g.face); R.u32(g.gid); R.f(g.x); R.f(g.y); R.f(g.px); R.f(g.asc); R.f(g.below); R.u32(g.byte);
        R.i(g.bold); R.i(g.slant); R.i(g.blank);
    }
    R.i((int)l.clusters.size());
    for (const font::Cluster& c : l.clusters)
    {
        R.u32(c.byte_from); R.u32(c.byte_to); R.f(c.x0); R.f(c.x1); R.i(c.rtl); R.i(c.level);
    }
}

bool font_op(const std::string& name)
{
    using namespace font;
    if (name == "f_fresh")
    {
        set_em_sizes(false);
        set_kerning(true);
        set_resolver(nullptr);
        set_fallback_loader(nullptr);
        set_default(nullptr, 16.0f);
        set_default_family("");
        set_style_family("");
        set_app_font("", 0.0f);
        set_frame_scale(1.0f);
        set_raster(Raster::Stb);
        set_smoothing(Smoothing::Classic);
        reset_atlas();
    }
    else if (name == "f_load") { Face* f = load_file(hex().c_str()); faces.push_back(f); rface(f); }
    else if (name == "f_load_mem")
    {
        // the file's bytes, cut to `keep` when that is above 0: a font cut short is refused
        const std::string path = hex();
        const size_t keep = (size_t)n();
        std::ifstream fi(path, std::ios::binary);
        std::string bytes((std::istreambuf_iterator<char>(fi)), std::istreambuf_iterator<char>());
        if (keep > 0 && keep < bytes.size())
            bytes.resize(keep);
        Face* f = load_memory(bytes.data(), bytes.size(), true);
        faces.push_back(f);
        rface(f);
    }
    else if (name == "f_named")
    {
        const std::string nm = hex(), path = hex();
        std::ifstream fi(path, std::ios::binary);
        std::string bytes((std::istreambuf_iterator<char>(fi)), std::istreambuf_iterator<char>());
        rface(find_named(nm.c_str()));
        Face* f = load_named(nm.c_str(), bytes.data(), bytes.size(), true);
        faces.push_back(f);
        rface(f);
        rface(find_named(nm.c_str()));
    }
    else if (name == "f_reg") { const std::string fam = hex(); const int w = (int)n(); const bool it = n() != 0; register_face(fam.c_str(), w, it, face()); R.u32(generation()); }
    else if (name == "f_default") { Face* f = face(); set_default(f, this->f()); rface(default_face()); R.f(default_size()); }
    else if (name == "f_default_scale") set_default_scale(f());
    else if (name == "f_default_family") { set_default_family(hex().c_str()); rstr(default_family()); }
    else if (name == "f_style_family") { set_style_family(hex().c_str()); rstr(style_family()); rstr(default_family()); }
    else if (name == "f_app") { const std::string fam = hex(); set_app_font(fam.c_str(), f()); rstr(app_family()); R.f(app_size()); }
    else if (name == "f_frame_scale") { set_frame_scale(f()); R.f(frame_scale()); }
    else if (name == "f_em") { set_em_sizes(n() != 0); R.i(em_sizes()); }
    else if (name == "f_kerning") { set_kerning(n() != 0); R.i(kerning()); }
    else if (name == "f_pool")
    {
        g_pool.clear();
        const int k = (int)n();
        for (int i = 0; i < k; ++i)
            g_pool.push_back(face());
        const int64_t which = n();
        set_resolver(which & 1 ? &test_resolver : nullptr);
        set_fallback_loader(which & 2 ? &test_fallback : nullptr);
    }
    else if (name == "f_select")
    {
        const std::string fam = hex();
        const int w = (int)n();
        const bool it = n() != 0;
        const Selected s = select(fam.empty() ? nullptr : fam.c_str(), w, it);
        rface(s.face); R.i(s.fake_bold); R.i(s.fake_italic);
        rface(face_for(fam.c_str(), w, it));
        R.u32(generation());
    }
    else if (name == "f_metrics")
    {
        Face* fc = face();
        const float px = f();
        R.f(ascent(fc, px)); R.f(descent(fc, px)); R.f(line_gap(fc, px)); R.f(line_height(fc, px));
        for (int w : { 400, 700, 250 })
        {
            float under = 0.0f, thick = 0.0f;
            decoration_metrics(fc, px, w, under, thick);
            R.f(under); R.f(thick);
        }
        int w = 0; bool it = false;
        face_style(fc, &w, &it);
        R.i(w); R.i(it);
        R.f(style_px(px)); R.f(style_em_px(px)); R.f(default_size()); R.f(size_px(px)); R.f(size_px(0.0f));
        R.f(text_px(px, true)); R.f(text_px(0.0f, true)); R.f(text_px(0.0f, false));
        R.f(embolden_by(px, 1)); R.f(embolden_by(px, 2)); R.f(line_offset(3, px)); R.f(snap_down(px));
        const char* tf = text_family(std::string(), true);
        R.i(tf ? 1 : 0);
        if (tf) rstr(tf);
    }
    else if (name == "f_names") { Face* fc = face(); rstr(family_name(fc)); rstr(typographic_family(fc)); }
    else if (name == "f_adv")
    {
        Face* fc = face();
        const float px = f();
        const int k = (int)n();
        for (int i = 0; i < k; ++i)
        {
            const char32_t cp = (char32_t)n();
            R.f(advance(fc, cp, px)); R.i(has_glyph(fc, cp));
        }
    }
    else if (name == "f_kern")
    {
        Face* fc = face();
        const float px = f();
        const int k = (int)n();
        for (int i = 0; i < k; ++i)
        {
            const char32_t a = (char32_t)n(), b = (char32_t)n();
            R.f(kern(fc, a, b, px));
        }
    }
    else if (name == "f_style")
    {
        fst = Style{};
        fst.face = face(); fst.px = f(); fst.fake_bold = (int)n(); fst.fake_italic = n() != 0; fst.line_height = f();
        fst.sdf = n() != 0; fst.exact_x = n() != 0; fst.tab_stops = n() != 0; fst.letter_spacing = f();
        fst.word_spacing = f(); fst.small_caps = n() != 0; fst.space_extra = f(); fst.rtl_default = n() != 0;
    }
    else if (name == "f_hyph")
    {
        // after f_style, which starts a new Style
        fst.hyphenate = n() != 0;
        flang  = hex();
        fhlang = hex();
        fst.lang      = flang.empty() ? nullptr : flang.c_str();
        fst.hyph_lang = fhlang.empty() ? nullptr : fhlang.c_str();
    }
    else if (name == "f_dir") fst.dir = (uint8_t)n();   // after f_style
    else if (name == "f_spans")
    {
        fspans.clear();
        const int k = (int)n();
        for (int i = 0; i < k; ++i)
        {
            Span s;
            s.from = (size_t)n(); s.to = (size_t)n(); s.face = face(); s.px = f(); s.col = (uint32_t)n();
            s.has_col = n() != 0; s.has_style = n() != 0; s.fake_bold = (int)n(); s.fake_italic = n() != 0;
            s.deco = (uint8_t)n();
            fspans.push_back(s);
        }
    }
    else if (name == "f_text") ftext = hex();
    else if (name == "f_cps")
    {
        fcps.clear();
        const int k = (int)n();
        for (int i = 0; i < k; ++i)
            fcps.push_back((char32_t)n());
    }
    else if (name == "f_layout")
    {
        const float ww = f();
        const Wrap wrap = (Wrap)n();
        const int max_lines = (int)n();
        const Elide el = (Elide)n();
        const char* b = ftext.data();
        if (n() != 0)
            lay_out(flay, fst, b, b + ftext.size(), ww, wrap, max_lines, el);
        else
            lay_out(flay, fst, b, b + ftext.size(), fspans.data(), (int)fspans.size(), ww, wrap, max_lines, el);
        rlayout(flay);
    }
    else if (name == "f_draw")
    {
        const Vec2 at = v2();
        const uint32_t col = (uint32_t)n();
        const int align = (int)n();
        const float bw = f();
        draw(&dl, fst, flay, ftext.data(), fspans.data(), (int)fspans.size(), at, col, align, bw);
    }
    else if (name == "f_hit")
    {
        const Vec2 at = v2();
        const int align = (int)n();
        const float bw = f();
        const int k = (int)n();
        for (int i = 0; i < k; ++i)
        {
            const Vec2 p = v2();
            R.u64((uint64_t)hit(fst, flay, ftext.data(), fspans.data(), (int)fspans.size(), at, align, bw, p));
        }
    }
    else if (name == "f_lines")
    {
        const float x = f();
        const int align = (int)n();
        const float bw = f();
        for (size_t i = 0; i <= flay.lines.size(); ++i)
        {
            R.f(line_left(fst, flay, ftext.data(), i, x, align, bw));
            R.f(justify_space(flay, ftext.data(), i, align, bw));
        }
    }
    else if (name == "f_measure")
    {
        Face* fc = face();
        const float px = f(), ww = f();
        const char* b = ftext.data();
        const Measured m = measure(fc, px, b, b + ftext.size(), ww);
        R.f(m.w); R.f(m.h); R.i(m.lines);
        R.u64((uint64_t)(wrap_position(fc, px, b, b + ftext.size(), ww) - b));
    }
    else if (name == "f_draw_text")
    {
        Face* fc = face();
        const float px = f();
        const Vec2 at = v2();
        const uint32_t col = (uint32_t)n();
        const char* b = ftext.data();
        draw(&dl, fc, px, at, col, b, b + ftext.size(), f());
    }
    else if (name == "f_draw_cps")
    {
        Face* fc = face();
        const float px = f();
        const Vec2 at = v2();
        const uint32_t col = (uint32_t)n();
        const size_t from = (size_t)n(), to = (size_t)n();
        draw(&dl, fc, px, at, col, fcps, from, to);
    }
    else if (name == "f_draw_styled")
    {
        const Vec2 at = v2();
        const uint32_t col = (uint32_t)n();
        const size_t from = (size_t)n(), to = (size_t)n();
        draw(&dl, fst, at, col, fcps, from, to);
        for (char32_t c : fcps)
            R.f(advance(fst, c));
        for (size_t i = 0; i + 1 < fcps.size(); ++i)
            R.f(kern(fst, fcps[i], fcps[i + 1]));
    }
    else if (name == "f_gid")
    {
        Face* fc = face();
        const float px = f();
        const int gid = (int)n(), bold = (int)n();
        const bool slant = n() != 0;
        const Vec2 at = v2();
        R.i(detail::put_gid(&dl, fc, px, gid, bold, slant, at.x, at.y, (uint32_t)n(), nullptr));
    }
    else if (name == "f_deco")
    {
        Face* fc = face();
        const float px = f();
        const int bold = (int)n();
        const uint8_t deco = (uint8_t)n();
        const float x0 = f(), x1 = f(), base = f();
        draw_decoration(&dl, fc, px, bold, deco, x0, x1, base, (uint32_t)n());
    }
    else if (name == "f_edit")
    {
        const size_t from = (size_t)n(), to = (size_t)n();
        R.i(edit_complex(fst, fcps, from, to));
        edit_layout(fedit, fst, fcps, from, to);
        R.i(fedit.cx); R.i(fedit.rtl); R.f(edit_width(fedit)); rlayout(fedit.lay);
        rstr(fedit.u8);
        for (uint32_t b : fedit.cp_byte)
            R.u32(b);
        for (size_t p = from; p <= to; ++p)
            R.f(edit_caret_x(fedit, p));
        R.u64(edit_position_at(fedit, f()));
        std::vector<std::pair<float, float>> sel;
        const size_t a = (size_t)n(), b = (size_t)n();
        edit_selection(fedit, a, b, sel);
        R.i((int)sel.size());
        for (const auto& s : sel) { R.f(s.first); R.f(s.second); }
        const Vec2 at = v2();
        const uint32_t col = (uint32_t)n();
        edit_draw(&dl, fst, fedit, at, col, a, b, (uint32_t)n());
    }
    else if (name == "f_frame") { frame_begin(); R.u32(draw_shared().white_tex); R.f(draw_shared().white_uv.x); R.f(draw_shared().white_uv.y); }
    else if (name == "f_flush") flush_uploads();
    else if (name == "f_reset") { reset_atlas(); R.u32(atlas_epoch()); }
    else if (name == "f_lost") font::graphics_lost();
    else if (name == "f_sdf") detail::enable_sdf();
    else if (name == "f_raster") { set_raster((Raster)n()); R.i((int)raster()); }
    else if (name == "f_smoothing") { set_smoothing((Smoothing)n()); R.i((int)smoothing()); }
    else if (name == "p_text")
    {
        const std::string fam = hex();
        const float px = f();
        const int w = (int)n();
        const bool it = n() != 0;
        const std::string txt = hex();
        const Vec2 at = v2();
        add_text_outline(path, fam.c_str(), px, w, it, txt.c_str(), at, n() != 0);
    }
    else if (name == "f_stats")
    {
        const AtlasStats a = atlas_stats();
        R.i(a.pages); R.i(a.glyphs); R.i(a.faces); R.i(a.page_w); R.i(a.page_h); R.u32(atlas_epoch());
    }
    else if (name == "f_pin")
    {
        const int w = (int)n(), h = (int)n();
        const int seed = (int)n();
        std::vector<uint8_t> px((size_t)(w > 0 ? w : 0) * (size_t)(h > 0 ? h : 0));
        for (size_t i = 0; i < px.size(); ++i)
            px[i] = (uint8_t)(i * 7 + (size_t)seed);
        int id = -1;
        const bool ok = pinned_block(w, h, px.data(), id);
        R.i(ok); R.i(ok ? id : -1);
    }
    else if (name == "f_pin_at")
    {
        AtlasBlock b;
        const bool ok = pinned_block_at((int)n(), b);
        R.i(ok);
        if (ok) { R.u32(b.tex); R.f(b.u0); R.f(b.v0); R.f(b.du); R.f(b.dv); }
    }
#ifdef DRAW_RUN_GL
    else if (name == "tex_all") {}   // the textures are the GPU's: the pictures say
#else
    else if (name == "tex_all")
    {
        // the newest ten textures, in id order: the atlas pages among them (a lost
        // context leaves the old ones behind, and hashing them all grows without end)
        size_t skip = gpu::g_null.size() > 10 ? gpu::g_null.size() - 10 : 0;
        for (const auto& kv : gpu::g_null)
        {
            if (skip > 0)
            {
                --skip;
                continue;
            }
            R.u32(kv.first); R.i(kv.second.w); R.i(kv.second.h); R.i((int)kv.second.fmt);
            R.bytes(kv.second.px.data(), kv.second.px.size());
            R.u32(texture_version(kv.first));
        }
    }
#endif
    else
        return false;
    return true;
}
