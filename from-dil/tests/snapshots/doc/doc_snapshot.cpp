// What dil::doc does with every chapter under samples/ and books/: the page
// count, every line's place, each page's first position, the anchors, hit tests
// and links, at four page/type sizes and one justified setting; and pictures of
// the pages. It uses only dil/doc/dil_doc.h, so it holds whatever engine is
// behind that header.
//
//   D <pages> <width> <height> <docHeight> <length>
//   T <title>
//   B <pos> <len> <top> <bottom> <lines>
//   L <x> <y> <w> <start> <len>
//   I <pos> <w> <h>
//   P <page> <firstPosition>
//   A <name> <position> <page> <y>
//   H <page> <x> <y> <fuzzy> <exact> <pageOfPosition>
//   K <page> <x> <y> <link>          first place each link is found
//   G <page> <x> <y> <image>         first place each picture is found
#include "doc_host.dil.h"

#include "snapshot.h"

#include <stdarg.h>

#include "dil/doc/dil_doc.h"
#include "dil/render/dil_font.h"
#include "dil/test/dil_test_screen.h"

#include <algorithm>
#include <map>
#include <set>
#include <vector>

namespace fs = std::filesystem;

namespace {

struct Config
{
    const char* name;
    float pt, pw, ph, lh;
    bool  justify;
};

const Config kConfigs[] = {
    { "a", 12, 390, 700, 1.0f, false },
    { "b", 18, 390, 700, 1.0f, false },
    { "c", 12, 600, 900, 1.0f, false },
    { "d", 18, 600, 900, 1.0f, false },
    { "e", 14, 390, 700, 1.5f, true },
};

struct Size2 { float w, h; };

// "name w h" lines: the natural size of each picture, by file name.
std::map<std::string, Size2> picture_sizes(const fs::path& dir)
{
    std::map<std::string, Size2> out;
    std::ifstream f(dir / "images.txt");
    std::string name;
    Size2 s;
    while (f >> name >> s.w >> s.h)
        out[name] = s;
    return out;
}

std::string base_name(std::string href)
{
    const size_t hash = href.find('#');
    if (hash != std::string::npos)
        href.resize(hash);
    const size_t slash = href.find_last_of('/');
    return slash == std::string::npos ? href : href.substr(slash + 1);
}

// Every id="..." and name="..." of the markup, in order, once each.
std::vector<std::string> anchors_of(const std::string& html)
{
    std::vector<std::string> out;
    std::set<std::string> seen;
    for (const char* key : { " id=\"", " name=\"" })
        for (size_t at = html.find(key); at != std::string::npos; at = html.find(key, at + 1))
        {
            const size_t a = at + strlen(key), b = html.find('"', a);
            if (b == std::string::npos)
                break;
            const std::string name = html.substr(a, b - a);
            if (seen.insert(name).second)
                out.push_back(name);
        }
    return out;
}

std::string one_line(std::string s)
{
    for (char& c : s)
        if (c == '\n' || c == '\r')
            c = ' ';
    return s;
}

void add(std::string& out, const char* fmt, ...)
{
    char buf[1024];
    va_list args;
    va_start(args, fmt);
    vsnprintf(buf, sizeof buf, fmt, args);
    va_end(args);
    out += buf;
}

void dump(dil::doc::Document& doc, const Config& cfg, const std::string& html, std::string& out)
{
    const int pages = doc.page_count();
    add(out, "D %d %.2f %.2f %.2f %d\n", pages, cfg.pw, cfg.ph, doc.document_height(), doc.length());
    add(out, "T %s\n", one_line(doc.title()).c_str());
    for (const dil::doc::BlockInfo& b : doc.dump())
    {
        add(out, "B %d %d %.2f %.2f %zu\n", b.pos, b.len, b.top, b.bottom, b.lines.size());
        for (const dil::doc::LineInfo& l : b.lines)
            add(out, "L %.2f %.2f %.2f %d %d\n", l.x, l.y, l.w, l.start, l.len);
        for (const dil::doc::BlockInfo::Img& im : b.images)
            add(out, "I %d %.2f %.2f\n", im.pos, im.w, im.h);
    }
    for (int p = 0; p < pages; ++p)
        add(out, "P %d %d\n", p, doc.first_position_of_page(p));
    for (const std::string& name : anchors_of(html))
    {
        const int pos = doc.position_of_anchor(name);
        add(out, "A %s %d %d %.2f\n", name.c_str(), pos, pos < 0 ? -1 : doc.page_of_position(pos),
            pos < 0 ? -1.0f : doc.y_of_position(pos));
    }

    const float page_h = doc.page_height();
    const float xs[] = { 2.0f, cfg.pw * 0.25f, cfg.pw * 0.5f, cfg.pw * 0.75f, cfg.pw - 2.0f };
    const float ys[] = { 2.0f, page_h * 0.25f, page_h * 0.5f, page_h * 0.75f, page_h - 2.0f };
    for (int p = 0; p < pages; ++p)
        for (float y : ys)
            for (float x : xs)
            {
                const float doc_y = (float)p * page_h + y;
                const int fuzzy = doc.hit_test(x, doc_y, false);
                add(out, "H %d %.1f %.1f %d %d %d\n", p, x, y, fuzzy, doc.hit_test(x, doc_y, true),
                    fuzzy < 0 ? -1 : doc.page_of_position(fuzzy));
            }

    std::set<std::string> links, pictures;
    for (int p = 0; p < pages; ++p)
        for (float y = 4.0f; y < page_h; y += 8.0f)
            for (float x = 4.0f; x < cfg.pw; x += 12.0f)
            {
                const float doc_y = (float)p * page_h + y;
                const std::string link = doc.link_at(x, doc_y);
                if (!link.empty() && links.insert(link).second)
                    add(out, "K %d %.1f %.1f %s\n", p, x, y, one_line(link).c_str());
                const std::string image = doc.image_at(x, doc_y);
                if (!image.empty() && pictures.insert(image).second)
                    add(out, "G %d %.1f %.1f %s\n", p, x, y, one_line(image).c_str());
            }
}

std::vector<fs::path> chapters(const fs::path& dir)
{
    std::vector<fs::path> out;
    for (const fs::directory_entry& e : fs::directory_iterator(dir))
    {
        const std::string ext = e.path().extension().string();
        if (ext == ".html" || ext == ".xhtml")
            out.push_back(e.path());
    }
    std::sort(out.begin(), out.end());
    return out;
}

// One folder of chapters. `every_page`: a picture of each page, at every
// config; otherwise of each chapter's first two pages at config a.
void run_folder(const std::string& group, const fs::path& dir, bool every_page)
{
    dil::test::Screen<ui::DocHost> screen;
    dil::font::set_em_sizes(true);
    const std::string root = SNAPSHOT_ROOT;
    const std::map<std::string, Size2> sizes = picture_sizes(dir);
    const std::vector<fs::path> files = chapters(dir);
    VERIFY2(!files.empty(), "no chapters in " + dir.string());

    int failures = 0;
    for (const fs::path& file : files)
    {
        std::string html;
        VERIFY2(snapshot::read_file(file.string(), html), "cannot read " + file.string());
        for (const Config& cfg : kConfigs)
        {
            dil::font::set_default(dil::font::default_face(), cfg.pt);
            dil::doc::Document doc;
            dil::doc::Pictures pics;
            pics.size = [&sizes](const std::string& href, float& w, float& h) {
                const auto it = sizes.find(base_name(href));
                if (it == sizes.end())
                    return false;
                w = it->second.w;
                h = it->second.h;
                return true;
            };
            doc.set_pictures(pics);
            dil::doc::Options opt;
            opt.font_px     = cfg.pt;
            opt.page_w      = cfg.pw;
            opt.page_h      = cfg.ph;
            opt.line_height = cfg.lh;
            opt.justify     = cfg.justify;
            doc.set_options(opt);
            doc.set_html(html.data(), html.data() + html.size());

            std::string out;
            dump(doc, cfg, html, out);
            const std::string name = group + "/" + file.stem().string() + "." + cfg.name;
            std::string why = snapshot::check_text(root, name + ".txt", out);

            const bool first_pages = !every_page && std::string(cfg.name) == "a";
            const int shots = every_page ? doc.page_count() : first_pages ? std::min(2, doc.page_count()) : 0;
            for (int p = 0; p < shots && why.empty(); ++p)
            {
                const int w = (int)cfg.pw, h = (int)cfg.ph;
                dil::font::frame_begin();
                dil::DrawList dl;
                dl.begin({ 0.0f, 0.0f, (float)w, (float)h });
                dl.add_rect_filled({ 0.0f, 0.0f }, { (float)w, (float)h }, 0xFFFFFFFFu);
                doc.draw_page(&dl, p, { 0.0f, 0.0f }, 1.0f);
                why = snapshot::check_image(root, name + ".p" + std::to_string(p) + ".png",
                                            dil::test::grab_draw_list(dl, w, h));
            }
            EXPECT2(why.empty(), why);
            if (!why.empty() && ++failures >= 8)
                return;
        }
    }
}

// Every folder of chapters under `group`; nothing if there is no such folder.
void run_books(const std::string& group)
{
    const fs::path dir = fs::path(SNAPSHOT_ROOT) / group;
    if (!fs::is_directory(dir))
        return;
    for (const fs::directory_entry& e : fs::directory_iterator(dir))
        if (e.is_directory())
            run_folder(group + "/" + e.path().filename().string(), e.path(), false);
}

// \n \t \r \\ \uXXXX and \UXXXXXXXX.
std::string unescape(const std::string& in)
{
    std::string out;
    for (size_t i = 0; i < in.size(); ++i)
    {
        if (in[i] != '\\' || i + 1 >= in.size())
        {
            out += in[i];
            continue;
        }
        const char c = in[++i];
        if (c == 'n') out += '\n';
        else if (c == 't') out += '\t';
        else if (c == 'r') out += '\r';
        else if (c == 'u' || c == 'U')
        {
            const size_t n = c == 'u' ? 4 : 8;
            const unsigned long cp = strtoul(in.substr(i + 1, n).c_str(), nullptr, 16);
            out += dil::doc::to_utf8(std::u32string(1, (char32_t)cp));
            i += n;
        }
        else out += c;
    }
    return out;
}

} // namespace

// doc/positions/cases.txt: the blocks, lines, pictures and anchors of each, by
// character position alone. The layout's numbers are left to the other records.
DIL_TEST(Doc, positions)
{
    dil::test::Screen<ui::DocHost> screen;
    dil::font::set_em_sizes(true);
    dil::font::set_default(dil::font::default_face(), 12.0f);
    const std::string root = SNAPSHOT_ROOT;
    std::ifstream in(fs::path(root) / "positions" / "cases.txt");
    VERIFY2((bool)in, "no positions/cases.txt");

    std::string line, out;
    while (std::getline(in, line))
    {
        if (!line.empty() && line.back() == '\r')
            line.pop_back();
        const size_t tab = line.find('\t');
        if (line.empty() || line[0] == '#' || tab == std::string::npos)
            continue;
        const std::string html = unescape(line.substr(tab + 1));
        dil::doc::Document doc;
        dil::doc::Pictures pics;
        pics.size = [](const std::string& href, float& w, float& h) {
            w = h = 20.0f;
            return href == "small.png";
        };
        doc.set_pictures(pics);
        dil::doc::Options opt;
        doc.set_options(opt);
        doc.set_html(html.data(), html.data() + html.size());

        add(out, "C %s\nD %d\n", line.substr(0, tab).c_str(), doc.length());
        for (const dil::doc::BlockInfo& b : doc.dump())
        {
            add(out, "B %d %d", b.pos, b.len);
            for (const dil::doc::LineInfo& l : b.lines)
                add(out, " L%d+%d", l.start, l.len);
            for (const dil::doc::BlockInfo::Img& im : b.images)
                add(out, " I%d", im.pos);
            add(out, "\n");
        }
        for (const std::string& name : anchors_of(html))
            add(out, "A %s %d\n", name.c_str(), doc.position_of_anchor(name));
    }
    const std::string why = snapshot::check_text(root, "positions.txt", out);
    EXPECT2(why.empty(), why);
}

DIL_TEST(Doc, samples)
{
    run_folder("samples", fs::path(SNAPSHOT_ROOT) / "samples", true);
}

// One input per tag and property, recorded from the engine before this one.
DIL_TEST(Doc, probes)
{
    run_folder("probes", fs::path(SNAPSHOT_ROOT) / "probes", true);
}

DIL_TEST(Doc, books)
{
    run_books("books");
}

// Fetched by fetch_books.py and recorded on this machine only.
DIL_TEST(Doc, books_local)
{
    run_books("books-local");
}
