// DIL's side of rdil-text's rich-text parity check (README.md, -Rich): for every file named
// on stdin, its text read twice -- as Markdown (markdown_to_markup, then parse) and as markup
// (parse) -- and each printed as FNV-1a hashes of the markup, the plain text, the runs and the
// links, in the format the Rust twin (crates/rdil-text/examples/rich_dump.rs) prints.

#include "dil/runtime/dil_rich.h"

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include <iostream>
#include <string>
#include <vector>

static uint64_t fnv(const void* p, size_t n, uint64_t h)
{
    const uint8_t* b = (const uint8_t*)p;
    for (size_t i = 0; i < n; ++i)
    {
        h ^= b[i];
        h *= 1099511628211ull;
    }
    return h;
}

static void one(const std::string& markup)
{
    std::string                       plain;
    std::vector<dil::rich::Run>       runs;
    std::vector<std::string>          links;
    dil::rich::parse(markup.data(), markup.data() + markup.size(), plain, runs, &links);
    uint64_t r = 1469598103934665603ull;
    for (const dil::rich::Run& x : runs)
    {
        r = fnv(&x.from, 4, r);
        r = fnv(&x.to, 4, r);
        r = fnv(&x.bold, 1, r);
        r = fnv(&x.italic, 1, r);
        r = fnv(&x.px, 4, r);
        r = fnv(&x.color, 4, r);
        const uint8_t hc = x.has_color ? 1 : 0;
        r = fnv(&hc, 1, r);
        r = fnv(&x.scale, 4, r);
        r = fnv(&x.link, 2, r);
        r = fnv(&x.underline, 1, r);
        r = fnv(&x.strike, 1, r);
    }
    uint64_t l = 1469598103934665603ull;
    for (const std::string& s : links)
        l = fnv(s.data(), s.size() + 1, l);   // with its NUL, as a separator
    printf("\t%016llx %016llx %d:%016llx %d:%016llx",
           (unsigned long long)fnv(markup.data(), markup.size(), 1469598103934665603ull),
           (unsigned long long)fnv(plain.data(), plain.size(), 1469598103934665603ull), (int)runs.size(),
           (unsigned long long)r, (int)links.size(), (unsigned long long)l);
}

// Well-formed UTF-8, as Rust's String::from_utf8 takes it: shortest forms, no surrogates,
// nothing past U+10FFFF.
static bool valid_utf8(const std::string& s)
{
    const unsigned char* p = (const unsigned char*)s.data();
    const size_t         n = s.size();
    for (size_t i = 0; i < n;)
    {
        const unsigned char c = p[i];
        size_t   len = 0;
        uint32_t cp  = 0;
        if (c < 0x80) { ++i; continue; }
        else if ((c & 0xE0) == 0xC0) { len = 2; cp = c & 0x1F; }
        else if ((c & 0xF0) == 0xE0) { len = 3; cp = c & 0x0F; }
        else if ((c & 0xF8) == 0xF0) { len = 4; cp = c & 0x07; }
        else return false;
        if (i + len > n)
            return false;
        for (size_t k = 1; k < len; ++k)
        {
            if ((p[i + k] & 0xC0) != 0x80)
                return false;
            cp = (cp << 6) | (p[i + k] & 0x3F);
        }
        if ((len == 2 && cp < 0x80) || (len == 3 && cp < 0x800) || (len == 4 && cp < 0x10000) ||
            cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF))
            return false;
        i += len;
    }
    return true;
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
        FILE* f = fopen(path.c_str(), "rb");
        if (!f)
        {
            printf("%s\tunreadable\n", path.c_str());
            continue;
        }
        std::string text;
        char        buf[65536];
        size_t      n;
        while ((n = fread(buf, 1, sizeof buf, f)) > 0)
            text.append(buf, n);
        fclose(f);
        // Text in rdil is a Rust String: what is not UTF-8 never reaches its parser, so a
        // damaged copy that is not is left out on both sides.
        if (!valid_utf8(text))
        {
            printf("%s\tnot UTF-8\n", path.c_str());
            continue;
        }
        printf("%s", path.c_str());
        one(dil::rich::markdown_to_markup(text.data(), text.data() + text.size()));
        one(text);
        printf("\t%d\n", dil::rich::looks_like_markup(text.data(), text.data() + text.size()) ? 1 : 0);
    }
    return 0;
}
