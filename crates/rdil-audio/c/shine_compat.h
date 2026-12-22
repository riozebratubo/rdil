// Force-included into the vendored shine sources (dil/third_party/shine) when
// they are built with MSVC's cl, which does not know GCC's
// __attribute__((unused)) that shine marks a few parameters with. clang-cl
// does, and so do GCC and clang. Not for anything else.
#pragma once

#if defined(_MSC_VER) && !defined(__clang__) && !defined(__attribute__)
#define __attribute__(x)
#endif
