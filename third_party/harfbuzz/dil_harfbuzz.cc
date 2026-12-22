// HarfBuzz 14.5.1 as one translation unit, trimmed for DIL (PLAN_COMPLEX_TEXT).
//
// Only compiled into an app that lists `TEXT shaping` (dil/cmake/dil_text.cmake);
// every other app links none of it. The upstream sources are in this directory
// exactly as released (MIT, see COPYING); what DIL turns off is here, so
// upgrading is replacing the files and reading this list once.
//
// What stays: the OpenType shapers (Arabic, Hebrew, Indic, USE, Khmer, Myanmar,
// Thai, Hangul), GSUB/GPOS, the built-in Unicode data, and colour (COLR v0/v1 as
// a paint API, CBDT/sbix as PNG blobs). What goes: AAT (Apple's tables), legacy
// kern, the fallback shaper, SVG glyphs, math, the name table, serialisation and
// everything that is a tool rather than a shaper.
#define HB_NO_AAT
#define HB_NO_LEGACY
#define HB_NO_FALLBACK_SHAPE
#define HB_NO_SVG
#define HB_NO_MATH
#define HB_NO_META
#define HB_NO_METRICS
#define HB_NO_STYLE
#define HB_NO_BUFFER_SERIALIZE
#define HB_NO_BUFFER_VERIFY
#define HB_NO_BUFFER_MESSAGE
#define HB_NO_ERRNO
#define HB_NO_GETENV
#define HB_NO_MMAP
#define HB_NO_OPEN
#define HB_NO_SETLOCALE
#define HB_NO_ATEXIT
#define HB_NO_OT_FETCH
#define HB_NO_SUBSET_DEPEND
#define HB_NO_UCD_UNASSIGNED
#define HB_NO_VAR_COMPOSITES

#include "OT/Var/VARC/VARC.cc"
#include "hb-aat-layout.cc"
#include "hb-aat-map.cc"
#include "hb-blob.cc"
#include "hb-buffer-serialize.cc"
#include "hb-buffer-verify.cc"
#include "hb-buffer.cc"
#include "hb-common.cc"
#include "hb-draw.cc"
#include "hb-face-builder.cc"
#include "hb-face.cc"
#include "hb-fallback-shape.cc"
#include "hb-font.cc"
#include "hb-map.cc"
#include "hb-number.cc"
#include "hb-ot-cff1-table.cc"
#include "hb-ot-cff2-table.cc"
#include "hb-ot-color.cc"
#include "hb-ot-face.cc"
#include "hb-ot-fetch.cc"
#include "hb-ot-font.cc"
#include "hb-ot-layout.cc"
#include "hb-ot-map.cc"
#include "hb-ot-math.cc"
#include "hb-ot-meta.cc"
#include "hb-ot-metrics.cc"
#include "hb-ot-name.cc"
#include "hb-ot-shape-fallback.cc"
#include "hb-ot-shape-normalize.cc"
#include "hb-ot-shape.cc"
#include "hb-ot-shaper-arabic.cc"
#include "hb-ot-shaper-default.cc"
#include "hb-ot-shaper-hangul.cc"
#include "hb-ot-shaper-hebrew.cc"
#include "hb-ot-shaper-indic-table.cc"
#include "hb-ot-shaper-indic.cc"
#include "hb-ot-shaper-khmer.cc"
#include "hb-ot-shaper-myanmar.cc"
#include "hb-ot-shaper-syllabic.cc"
#include "hb-ot-shaper-thai.cc"
#include "hb-ot-shaper-use.cc"
#include "hb-ot-shaper-vowel-constraints.cc"
#include "hb-ot-tag.cc"
#include "hb-ot-var.cc"
#include "hb-outline.cc"
#include "hb-paint-bounded.cc"
#include "hb-paint-extents.cc"
#include "hb-paint.cc"
#include "hb-set.cc"
#include "hb-shape-plan.cc"
#include "hb-shape.cc"
#include "hb-shaper.cc"
#include "hb-static.cc"
#include "hb-style.cc"
#include "hb-ucd.cc"
#include "hb-unicode.cc"
