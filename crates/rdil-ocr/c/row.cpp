// The one thing rdil-ocr asks of Tesseract that its C API does not give: a text line's
// row attributes (its height: x-height plus ascenders), DIL's line.height.
#include <tesseract/capi.h>
#include <tesseract/resultiterator.h>

extern "C" int rdil_tess_row_height(TessResultIterator* it, float* row_h)
{
    float desc = 0, asc = 0;
    *row_h = 0;
    if (!it)
        return 0;
    it->RowAttributes(row_h, &desc, &asc);
    return 1;
}
