#include "mini_app.h"

#include "mini.dil.h"

namespace app {

State state;

namespace {

dil::VecModel<ui::Row>& table()
{
    static dil::VecModel<ui::Row> m;
    return m;
}

} // namespace

dil::Model<ui::Row>* rows() { return &table(); }

void fill(int n)
{
    std::vector<ui::Row> rs;
    for (int i = 0; i < n; ++i)
    {
        ui::Row r;
        r.label = "row " + std::to_string(i);
        rs.push_back(r);
    }
    table().assign(std::move(rs));
}

int twice(int x) { return x * 2; }

Tally& tally()
{
    static Tally t;
    if (t.hits == 0)
        t.hits = 1;
    return t;
}

std::string label(int n)
{
    Tally& t = tally();
    t.hits += n;
    char buf[32];
    snprintf(buf, sizeof buf, "%03d \xC3\x97 %.1f%%", t.hits, 2.5);
    return buf;
}

} // namespace app
