/* rdil's shim over dav1d (DECISIONS.md D20): the calls rdil-image's AVIF decoder makes,
 * with dav1d's structs kept on this side, so Rust mirrors none of their layouts. It is
 * DIL's `Av1` class (dil/runtime/dil_avif.cpp) as plain functions.
 */
#include <errno.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#include <dav1d/dav1d.h>

/* What Rust reads of a picture. */
typedef struct RdilDav1dInfo {
    int         w, h, bpc;
    int         layout;      /* 0 I400, 1 I420, 2 I422, 3 I444 */
    const void* data[3];
    ptrdiff_t   stride[2];
    int         has_seq;     /* the three below are the sequence header's */
    int         mtrx, pri, full_range;
} RdilDav1dInfo;

static void no_free(const uint8_t* data, void* cookie)
{
    (void)data;
    (void)cookie;
}

/* A decoder: one thread, no frame delay, one layer, frames no bigger than the limit. */
Dav1dContext* rdil_dav1d_open(unsigned frame_size_limit)
{
    Dav1dSettings s;
    Dav1dContext* c = NULL;
    dav1d_default_settings(&s);
    s.n_threads        = 1;
    s.max_frame_delay  = 1;
    s.all_layers       = 0;
    s.frame_size_limit = frame_size_limit;
    s.logger.callback  = NULL; /* its complaints become the caller's */
    if (dav1d_open(&c, &s) < 0)
        return NULL;
    return c;
}

void rdil_dav1d_close(Dav1dContext* c)
{
    if (c)
        dav1d_close(&c);
}

/* Forgets every frame it holds: the next data starts afresh. */
void rdil_dav1d_flush(Dav1dContext* c)
{
    if (c)
        dav1d_flush(c);
}

/* One temporal unit in, the frame it shows out (the caller's to rdil_dav1d_picture_free).
 * 0 a picture; 1 data the decoder would not take; 2 data that shows no picture; 3 data
 * that does not decode. `data` has to stay where it is until the picture is freed. */
int rdil_dav1d_decode(Dav1dContext* c, const uint8_t* data, size_t size, Dav1dPicture** out)
{
    Dav1dData     d;
    Dav1dPicture* pic;
    int           guard;
    *out = NULL;
    memset(&d, 0, sizeof(d));
    if (!c || dav1d_data_wrap(&d, data, size, &no_free, NULL) < 0)
        return 1;
    pic = (Dav1dPicture*)calloc(1, sizeof(Dav1dPicture));
    if (!pic)
    {
        dav1d_data_unref(&d);
        return 3;
    }
    for (guard = 0; guard < 64; ++guard)
    {
        int r = 0;
        if (d.sz > 0)
        {
            r = dav1d_send_data(c, &d);
            if (r < 0 && r != DAV1D_ERR(EAGAIN))
                break;
        }
        r = dav1d_get_picture(c, pic);
        if (r == 0)
        {
            if (d.sz > 0)
                dav1d_data_unref(&d);
            *out = pic;
            return 0;
        }
        if (r != DAV1D_ERR(EAGAIN))
            break;
        if (d.sz == 0)
        {
            free(pic);
            return 2;
        }
    }
    if (d.sz > 0)
        dav1d_data_unref(&d);
    free(pic);
    return 3;
}

void rdil_dav1d_picture_free(Dav1dPicture* p)
{
    if (!p)
        return;
    dav1d_picture_unref(p);
    free(p);
}

void rdil_dav1d_picture_info(const Dav1dPicture* p, RdilDav1dInfo* o)
{
    memset(o, 0, sizeof(*o));
    o->w         = p->p.w;
    o->h         = p->p.h;
    o->bpc       = p->p.bpc;
    o->layout    = (int)p->p.layout;
    o->data[0]   = p->data[0];
    o->data[1]   = p->data[1];
    o->data[2]   = p->data[2];
    o->stride[0] = p->stride[0];
    o->stride[1] = p->stride[1];
    if (p->seq_hdr)
    {
        o->has_seq    = 1;
        o->mtrx       = (int)p->seq_hdr->mtrx;
        o->pri        = (int)p->seq_hdr->pri;
        o->full_range = p->seq_hdr->color_range != 0;
    }
}
