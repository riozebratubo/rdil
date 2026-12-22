// The app's own class for screens/native_object1.cxx.dil (`native object`, dilc's side).
#pragma once

#include "dil/runtime/dil_signal.h"

namespace app {

struct Counter
{
    int count() const { return n_; }
    void set_count(int v) { n_ = v; }
    void bump(int by)
    {
        n_ += by;
        bumped(n_);
    }

    dil::Signal<int> bumped;

private:
    int n_ = 0;
};

} // namespace app
