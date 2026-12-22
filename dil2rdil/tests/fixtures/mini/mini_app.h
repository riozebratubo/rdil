#pragma once

// What mini.dil's native blocks reach for: one of each shape dil2rdil translates.

#include "dil/net/dil_net.h"
#include "dil/runtime/dil_model.h"

#include <string>
#include <vector>

namespace ui {
struct Row;
}

namespace app {

// what the app keeps outside the screen: a global
struct State
{
    int         count = 0;
    std::string where = ".";
};

extern State state;

// a template over the screen, called with `self`
template <class Screen>
void bump(Screen& s)
{
    s.set_count(s.count() + 1);
    state.count += 1;
}

// the screen kept for a callback that writes it later
template <class Screen>
void fetch_later(Screen& s)
{
    Screen* screen = &s;
    dil::net::get(s.url(), [screen](const dil::net::Response& r) {
        screen->set_name(r.summary());
    });
}

// an app model, filled from C++
dil::Model<ui::Row>* rows();
void                 fill(int n);
int                  twice(int x);

// a counter kept by an accessor with a lazy start, a label made by snprintf
struct Tally
{
    int hits = 0;
};
Tally&      tally();
std::string label(int n);

} // namespace app
