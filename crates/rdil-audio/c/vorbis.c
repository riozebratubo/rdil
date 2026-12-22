/* stb_vorbis behind a plain ABI for rdil-audio (DIL's dil_audio_ogg.cpp). */
#if defined(_MSC_VER)
#pragma warning(push, 0)
#endif
#include "stb_vorbis.c"
#if defined(_MSC_VER)
#pragma warning(pop)
#endif

void* rdil_vorbis_open(const unsigned char* data, int size, int* rate, int* channels, unsigned* samples)
{
    int err = 0;
    stb_vorbis* v = stb_vorbis_open_memory(data, size, &err, 0);
    stb_vorbis_info info;
    if (!v)
        return 0;
    info = stb_vorbis_get_info(v);
    *rate = (int)info.sample_rate;
    *channels = info.channels;
    *samples = stb_vorbis_stream_length_in_samples(v);
    return v;
}

int rdil_vorbis_read(void* v, int channels, float* out, int samples)
{
    return stb_vorbis_get_samples_float_interleaved((stb_vorbis*)v, channels, out, samples);
}

int rdil_vorbis_seek(void* v, unsigned frame) { return stb_vorbis_seek((stb_vorbis*)v, frame); }
void rdil_vorbis_close(void* v) { stb_vorbis_close((stb_vorbis*)v); }
