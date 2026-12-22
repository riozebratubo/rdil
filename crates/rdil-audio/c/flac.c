/* dr_flac behind a plain ABI for rdil-audio (DIL's dil_audio_flac.cpp). */
#define DR_FLAC_IMPLEMENTATION
#define DR_FLAC_NO_STDIO
#define DR_FLAC_NO_WCHAR
#include "dr_flac.h"
#include <stdint.h>
#include <stddef.h>

typedef size_t (*rdil_read_fn)(void* user, void* out, size_t bytes);
/* origin: 0 set, 1 current, 2 end */
typedef int (*rdil_seek_fn)(void* user, int64_t offset, int origin);
typedef int (*rdil_tell_fn)(void* user, int64_t* at);

typedef struct
{
    rdil_read_fn rd;
    rdil_seek_fn sk;
    rdil_tell_fn tl;
    void* user;
} rdil_flac_io;

static rdil_flac_io* io_of(void* p) { return (rdil_flac_io*)p; }
static size_t on_read(void* p, void* out, size_t n) { return io_of(p)->rd(io_of(p)->user, out, n); }
static drflac_bool32 on_seek(void* p, int offset, drflac_seek_origin origin)
{
    int o = origin == DRFLAC_SEEK_CUR ? 1 : (origin == DRFLAC_SEEK_END ? 2 : 0);
    return io_of(p)->sk(io_of(p)->user, offset, o) ? DRFLAC_TRUE : DRFLAC_FALSE;
}
static drflac_bool32 on_tell(void* p, drflac_int64* at)
{
    int64_t a = 0;
    int ok = io_of(p)->tl(io_of(p)->user, &a);
    *at = (drflac_int64)a;
    return ok ? DRFLAC_TRUE : DRFLAC_FALSE;
}

/* `io` lives as long as the decoder (the caller keeps it). */
void* rdil_flac_open(rdil_flac_io* io, int* rate, int* channels, uint64_t* frames)
{
    drflac* f = drflac_open(on_read, on_seek, on_tell, io, 0);
    if (!f)
        return 0;
    *rate = (int)f->sampleRate;
    *channels = f->channels;
    *frames = f->totalPCMFrameCount;
    return f;
}

uint64_t rdil_flac_read(void* f, uint64_t frames, float* out) { return drflac_read_pcm_frames_f32((drflac*)f, frames, out); }
int rdil_flac_seek(void* f, uint64_t frame) { return drflac_seek_to_pcm_frame((drflac*)f, frame) == DRFLAC_TRUE; }
void rdil_flac_close(void* f) { drflac_close((drflac*)f); }
