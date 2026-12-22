// The app's own struct for screens/native_struct1.cxx.dil (`native struct`, dilc's side).
#pragma once

namespace app {

struct Meta
{
    int id     = 0;
    int weight = 0;
    // (dilc writes == and != for a native struct itself)
};

} // namespace app
