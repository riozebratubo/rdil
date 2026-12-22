// The app's own class for screens/native_type1.cxx.dil (`native type`, dilc's side).
#pragma once

namespace app {

struct Box1
{
    int n = 7;
};

inline Box1* one_box()
{
    static Box1 b;
    return &b;
}

} // namespace app
