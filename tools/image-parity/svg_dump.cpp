// dilc's side of rdilc's SVG parity check (README.md): for every file named on stdin, the
// error compile_svg() gives, or the icon's numbers and an FNV-1a hash of every shape --
// the bytes of its ops, its points' float bits, its colours and stroke settings -- in the
// format crates' twin (rdilc/examples/svg_dump.rs) prints.

#include "dil_svg.h"

#include <stdint.h>
#include <stdio.h>
#include <string.h>

#include <iostream>
#include <string>
#include <vector>

static uint64_t g_h;
static void mix(const void* p, size_t n)
{
    const uint8_t* b = (const uint8_t*)p;
    for (size_t i = 0; i < n; ++i)
    {
        g_h ^= b[i];
        g_h *= 1099511628211ull;
    }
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

        dilc::SvgIcon icon;
        std::string   why;
        if (!dilc::compile_svg(text, icon, why))
        {
            // fwrite, not %s: a message may quote a NUL from the file, as rdilc's does
            printf("%s\terr: ", path.c_str());
            fwrite(why.data(), 1, why.size(), stdout);
            printf("\n");
            continue;
        }
        g_h = 1469598103934665603ull;
        for (const dilc::SvgPath& p : icon.paths)
        {
            mix(p.ops.data(), p.ops.size());
            mix(p.pts.data(), p.pts.size() * sizeof(float));
            mix(&p.fill, 4);
            mix(&p.stroke, 4);
            mix(&p.stroke_width, 4);
            mix(&p.miter_limit, 4);
            mix(&p.cap, 1);
            mix(&p.join, 1);
            mix(&p.even_odd, 1);
        }
        printf("%s\t%.9g %.9g %.9g %.9g\t%.9g x %.9g\t%d\t%016llx\n", path.c_str(), icon.vb_x, icon.vb_y, icon.vb_w,
               icon.vb_h, icon.width, icon.height, (int)icon.paths.size(), (unsigned long long)g_h);
    }
    return 0;
}
