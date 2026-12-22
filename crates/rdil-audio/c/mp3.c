/* minimp3 behind a plain ABI for rdil-audio (DIL's dil_audio_mp3.cpp). */
#define MINIMP3_IMPLEMENTATION
#define MINIMP3_FLOAT_OUTPUT
#include "minimp3_ex.h"
#include <stdlib.h>
#include <string.h>

typedef size_t (*rdil_read_fn)(void* buf, size_t size, void* user);
typedef int (*rdil_seek_fn)(uint64_t pos, void* user);

typedef struct
{
    mp3dec_ex_t dec;
    mp3dec_io_t io;
} rdil_mp3;

void* rdil_mp3_open(const uint8_t* data, size_t size, rdil_read_fn rd, rdil_seek_fn sk, void* user)
{
    rdil_mp3* m = (rdil_mp3*)calloc(1, sizeof *m);
    int rc;
    if (!m)
        return 0;
    if (data)
        rc = mp3dec_ex_open_buf(&m->dec, data, size, MP3D_SEEK_TO_SAMPLE);
    else
    {
        m->io.read = rd;
        m->io.read_data = user;
        m->io.seek = sk;
        m->io.seek_data = user;
        rc = mp3dec_ex_open_cb(&m->dec, &m->io, MP3D_SEEK_TO_SAMPLE);
    }
    if (rc != 0 || m->dec.info.channels < 1 || m->dec.info.hz < 1)
    {
        if (rc == 0)
            mp3dec_ex_close(&m->dec);
        free(m);
        return 0;
    }
    return m;
}

void rdil_mp3_info(void* p, int* hz, int* channels, uint64_t* samples)
{
    rdil_mp3* m = (rdil_mp3*)p;
    *hz = m->dec.info.hz;
    *channels = m->dec.info.channels;
    *samples = m->dec.samples;
}

size_t rdil_mp3_read(void* p, float* out, size_t samples) { return mp3dec_ex_read(&((rdil_mp3*)p)->dec, out, samples); }
int rdil_mp3_seek(void* p, uint64_t sample) { return mp3dec_ex_seek(&((rdil_mp3*)p)->dec, sample); }

void rdil_mp3_close(void* p)
{
    rdil_mp3* m = (rdil_mp3*)p;
    mp3dec_ex_close(&m->dec);
    free(m);
}
