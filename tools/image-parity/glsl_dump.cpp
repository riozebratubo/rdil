// DIL's side of rdilc's GLSL-subset parity check (README.md, -Glsl): for every shader text
// named on stdin, one line with what dilc's front end makes of it in six ways --
//   F  glsl_to_gles(text) as a ShaderEffect fragment     V  the same as a vertex stage
//   I  effect_interface(), then glsl_to_gles of what it leaves (fragment)
//   IV effect_interface() then effect_interface_vertex(), then glsl_to_gles (vertex)
//   P  parse() as a fragment: facts, wraps, vector compares and do-loops
//   B  parse() in builtin mode (fragment, then vertex)
// -- each "ok:<length>:<FNV-1a of the text>" or "err:<message>", in the format the Rust
// twin (rdilc/examples/glsl_dump.rs) prints. With --full <file> it prints F's text whole.

#include "dil_glsl_subset.h"
#include "dil_stack.h"
#include "dil_hlsl.h"
#include "dil_msl.h"
#include "dil_spirv.h"

#include <stdint.h>
#include <stdio.h>

#include <fstream>
#include <iostream>
#include <sstream>
#include <string>

using namespace dilc::glsl;

static uint64_t fnv(const std::string& s)
{
    uint64_t h = 1469598103934665603ull;
    for (unsigned char c : s)
    {
        h ^= c;
        h *= 1099511628211ull;
    }
    return h;
}

static std::string one_line(std::string s)
{
    for (char& c : s)
        if (c == '\n' || c == '\r' || c == '\t')
            c = ' ';
    return s;
}

static std::string ok_text(const std::string& s)
{
    char b[64];
    snprintf(b, sizeof b, "ok:%zu:%016llx", s.size(), (unsigned long long)fnv(s));
    return b;
}

// The HLSL translator: the body and the whole program around it.
static std::string hlsl(const std::string& text, const EffectIface* f, bool vertex)
{
    dilc::HlslResult r = dilc::glsl_to_hlsl(text, f, vertex);
    if (!r.ok)
        return "err:" + one_line(r.error);
    return ok_text(r.body) + ":" + ok_text(vertex ? dilc::hlsl_vertex_program(r.body) : dilc::hlsl_program(r.body));
}

// The MSL translator: the library, plus a built-in's uniform layout.
static std::string msl_text(const dilc::MslResult& r)
{
    if (!r.ok)
        return "err:" + one_line(r.error);
    std::string u = std::to_string(r.uniform_size);
    for (const dilc::MslUniform& m : r.uniforms)
        u += ";" + m.name + "," + std::to_string(m.offset) + "," + std::to_string(m.size);
    return ok_text(r.source) + ":" + ok_text(u);
}

// The SPIR-V translator: the module's words (little-endian bytes), plus a built-in's block.
static std::string spirv_text(const dilc::SpirvResult& r)
{
    if (!r.ok)
        return "err:" + one_line(r.error);
    std::string bytes;
    for (uint32_t w : r.words)
        for (int k = 0; k < 4; ++k)
            bytes += (char)((w >> (8 * k)) & 0xFF);
    std::string u = std::to_string(r.uniform_size);
    for (const dilc::SpirvUniform& m : r.uniforms)
        u += ";" + m.name + "," + std::to_string(m.offset) + "," + std::to_string(m.size);
    return ok_text(bytes) + ":" + ok_text(u);
}

static std::string gles(const std::string& text, const EffectIface* f, bool vertex)
{
    GlesResult r = glsl_to_gles(text, f, vertex);
    return r.ok ? ok_text(r.source) : "err:" + one_line(r.error);
}

static std::string type_text(const Type& t)
{
    return std::to_string((int)t.base) + "." + std::to_string(t.n) + "." + (t.mat4 ? "1" : "0");
}

// parse()'s side tables as one text, hashed.
static std::string parsed(const std::string& text, const Options& o, bool vertex)
{
    ParseResult r = parse(text, o, vertex);
    if (!r.ok)
        return "err:" + one_line(r.error);
    std::ostringstream s;
    for (const TokenFact& f : r.facts)
    {
        int fi = -1;
        for (size_t i = 0; i < r.shader.funcs.size(); ++i)
            if (r.shader.funcs[i].get() == f.fn)
                fi = (int)i;
        s << f.pos << ',' << (int)f.kind << ',' << fi << ',' << f.name << ',' << type_text(f.arg) << ',' << f.value << ';';
    }
    s << '|';
    for (const TokenWrap& w : r.wraps)
        s << w.begin << ',' << w.end << ',' << w.open << ',' << w.close << ';';
    s << '|';
    for (const VecCompare& v : r.vec_compares)
        s << v.begin << ',' << v.end << ',' << (v.eq ? 1 : 0) << ';';
    s << '|';
    for (const DoLoopRange& d : r.do_loops)
        s << d.do_pos << ',' << d.while_pos << ',' << d.cond_begin << ',' << d.cond_end << ',' << d.semi_pos << ';';
    s << '|' << r.shader.vars.size() << ',' << r.shader.funcs.size() << ',' << r.shader.globals.size();
    return ok_text(s.str());
}

static bool read_file(const std::string& path, std::string& out)
{
    std::ifstream f(path, std::ios::binary);
    if (!f)
        return false;
    std::ostringstream ss;
    ss << f.rdbuf();
    out = ss.str();
    return true;
}

static int dump(int argc, char** argv);

int main(int argc, char** argv)
{
    // the stack dilc runs on (dil_stack.h): deep shaders recurse deep
    int rc = 0;
    dilc::run_with_stack((size_t)256 << 20, [&] { rc = dump(argc, argv); });
    return rc;
}

static int dump(int argc, char** argv)
{
    if (argc == 3 && std::string(argv[1]) == "--full")
    {
        std::string text;
        if (!read_file(argv[2], text))
            return 1;
        GlesResult r = glsl_to_gles(text, nullptr, false);
        fwrite(r.ok ? r.source.data() : r.error.data(), 1, r.ok ? r.source.size() : r.error.size(), stdout);
        return 0;
    }
    std::string path;
    while (std::getline(std::cin, path))
    {
        if (!path.empty() && path.back() == '\r')
            path.pop_back();
        if (path.size() >= 3 && (unsigned char)path[0] == 0xEF && (unsigned char)path[1] == 0xBB && (unsigned char)path[2] == 0xBF)
            path = path.substr(3);
        if (path.empty())
            continue;
        std::string text;
        if (!read_file(path, text))
        {
            printf("%s\tunreadable\n", path.c_str());
            continue;
        }
        std::string line = path;
        line += "\tF " + gles(text, nullptr, false);
        line += "\tV " + gles(text, nullptr, true);
        line += "\tH " + hlsl(text, nullptr, false);
        line += "\tHV " + hlsl(text, nullptr, true);
        line += "\tM " + msl_text(dilc::glsl_to_msl(text, nullptr));
        line += "\tMB " + msl_text(dilc::builtin_to_msl(text, dilc::MslStage::Fragment, "x", 2));
        line += "\tMBV " + msl_text(dilc::builtin_to_msl(text, dilc::MslStage::Vertex, "x", 0));
        line += "\tME " + msl_text(dilc::effect_builtin_to_msl(text, "x"));
        line += "\tS " + spirv_text(dilc::glsl_to_spirv(text, nullptr));
        line += "\tSB " + spirv_text(dilc::builtin_to_spirv(text, dilc::SpirvStage::Fragment, 2));
        line += "\tSBV " + spirv_text(dilc::builtin_to_spirv(text, dilc::SpirvStage::Vertex, 0));
        {
            EffectIface f;
            std::string stripped, error;
            if (!effect_interface(text, f, stripped, error))
                line += "\tI err:" + one_line(error) + "\tHI -\tMI -\tSI -\tIV -";
            else
            {
                line += "\tI " + gles(stripped, &f, false);
                line += "\tHI " + hlsl(stripped, &f, false);
                line += "\tMI " + msl_text(dilc::glsl_to_msl(stripped, &f));
                line += "\tSI " + spirv_text(dilc::glsl_to_spirv(stripped, &f));
                std::string vs;
                if (!effect_interface_vertex(text, f, vs, error))
                    line += "\tIV err:" + one_line(error);
                else
                    line += "\tIV " + gles(vs, &f, true);
            }
        }
        line += "\tP " + parsed(text, Options{}, false);
        Options b;
        b.builtin = true;
        line += "\tB " + parsed(text, b, false);
        line += "\tBV " + parsed(text, b, true);
        line += "\n";
        fwrite(line.data(), 1, line.size(), stdout);
    }
    return 0;
}
