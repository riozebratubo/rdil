// rdil-video's seam to FFmpeg: DIL's dil_ffmpeg.cpp (the libraries loaded at run time,
// the function table by decltype) and the parts of dil_video.cpp that reach into FFmpeg's
// structures (demuxing from a shared, access-time-keeping file; the decoders; swscale;
// swresample). Everything else -- the player's thread, the clock, tone mapping, turning,
// the sound's ring -- is Rust's (src/player.rs, src/convert.rs).
//
// Built against the headers of DIL's FFmpeg install (dil/third_party/ffmpeg/<platform>);
// the libraries are loaded from the folder rv_load() is given, else the program's own.

#if defined(_WIN32)
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#include <d3d11.h>   // as C++, before FFmpeg's header brings it in as C
#endif
extern "C" {
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/display.h>
#include <libavutil/hwcontext.h>
#include <libavutil/imgutils.h>
#include <libavutil/opt.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>
#include <libavcodec/mediacodec.h>   // Android's route; a stub in every other build
#if defined(_WIN32)
#include <libavutil/hwcontext_d3d11va.h>
#elif defined(__ANDROID__)
#include <libavutil/hwcontext_mediacodec.h>
#elif defined(__APPLE__)
#include <libavutil/hwcontext_videotoolbox.h>
#else
#include <libavutil/hwcontext_drm.h>
#endif
}
#include <cmath>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>
#if !defined(_WIN32)
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
#endif

#define RV_STR2(x) #x
#define RV_STR(x) RV_STR2(x)

namespace {

#define RV_AVUTIL(F)                                                                                  \
    F(av_frame_alloc) F(av_frame_free) F(av_frame_unref) F(av_malloc) F(av_free) F(av_strerror)        \
    F(av_log_set_level) F(av_display_rotation_get) F(av_channel_layout_default) F(av_channel_layout_uninit) \
    F(av_buffer_ref) F(av_buffer_unref) F(av_hwdevice_ctx_alloc) F(av_hwdevice_ctx_init)               \
    F(av_hwdevice_ctx_create) F(av_hwframe_map) F(av_frame_move_ref)
#define RV_AVCODEC(F)                                                                                 \
    F(avcodec_find_decoder) F(avcodec_alloc_context3) F(avcodec_free_context)                          \
    F(avcodec_parameters_to_context) F(avcodec_open2) F(avcodec_send_packet) F(avcodec_receive_frame) \
    F(avcodec_flush_buffers) F(av_packet_alloc) F(av_packet_free) F(av_packet_unref) F(av_packet_side_data_get) \
    F(avcodec_get_hw_config) F(avcodec_find_decoder_by_name) F(av_mediacodec_release_buffer)
#define RV_AVFORMAT(F)                                                                                \
    F(avformat_alloc_context) F(avformat_open_input) F(avformat_find_stream_info) F(avformat_close_input) \
    F(av_read_frame) F(av_seek_frame) F(avio_alloc_context) F(avio_context_free) F(av_find_best_stream)
#define RV_SWSCALE(F) F(sws_getCachedContext) F(sws_scale) F(sws_freeContext) F(sws_getCoefficients) F(sws_setColorspaceDetails)
#define RV_SWRESAMPLE(F) F(swr_alloc_set_opts2) F(swr_init) F(swr_convert) F(swr_free)

struct Ff
{
#define RV_MEMBER(name) decltype(&::name) name = nullptr;
    RV_AVUTIL(RV_MEMBER) RV_AVCODEC(RV_MEMBER) RV_AVFORMAT(RV_MEMBER) RV_SWSCALE(RV_MEMBER) RV_SWRESAMPLE(RV_MEMBER)
#undef RV_MEMBER
};

std::mutex  g_mu;
bool        g_tried = false, g_ok = false;
Ff          g_ff;
std::string g_err;
const Ff*   F = nullptr;

#if defined(_WIN32)
std::wstring widen(const std::string& s)
{
    const int    n = ::MultiByteToWideChar(CP_UTF8, 0, s.data(), (int)s.size(), nullptr, 0);
    std::wstring w((size_t)n, L'\0');
    ::MultiByteToWideChar(CP_UTF8, 0, s.data(), (int)s.size(), &w[0], n);
    return w;
}
void* open_lib(const std::string& dir, const char* name)
{
    HMODULE h = ::LoadLibraryExW(widen(dir + name).c_str(), nullptr, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!h)
        g_err = std::string("cannot load ") + name + " (error " + std::to_string(::GetLastError()) + ")";
    return (void*)h;
}
void* symbol(void* lib, const char* name) { return (void*)::GetProcAddress((HMODULE)lib, name); }
#else
void* open_lib(const std::string& dir, const char* name)
{
    void* h = ::dlopen((dir + name).c_str(), RTLD_NOW | RTLD_LOCAL);
    if (!h)
    {
        const char* why = ::dlerror();
        g_err           = std::string("cannot load ") + name + ": " + (why ? why : "");
    }
    return h;
}
void* symbol(void* lib, const char* name) { return ::dlsym(lib, name); }
#endif

bool load(std::string dir)
{
    if (!dir.empty() && dir.back() != '/' && dir.back() != '\\')
        dir += '/';
#if defined(_WIN32)
    void* avutil     = open_lib(dir, "avutil-" RV_STR(LIBAVUTIL_VERSION_MAJOR) ".dll");
    void* swresample = avutil ? open_lib(dir, "swresample-" RV_STR(LIBSWRESAMPLE_VERSION_MAJOR) ".dll") : nullptr;
    void* swscale    = swresample ? open_lib(dir, "swscale-" RV_STR(LIBSWSCALE_VERSION_MAJOR) ".dll") : nullptr;
    void* avcodec    = swscale ? open_lib(dir, "avcodec-" RV_STR(LIBAVCODEC_VERSION_MAJOR) ".dll") : nullptr;
    void* avformat   = avcodec ? open_lib(dir, "avformat-" RV_STR(LIBAVFORMAT_VERSION_MAJOR) ".dll") : nullptr;
#elif defined(__ANDROID__)
    // lib<name>.so in the APK's own library folder: by name, the app's namespace finds them
    // (`dir` is not used: the strings are also what the APK packer looks for).
    (void)dir;
    void* avutil     = open_lib("", "libavutil.so");
    void* swresample = avutil ? open_lib("", "libswresample.so") : nullptr;
    void* swscale    = swresample ? open_lib("", "libswscale.so") : nullptr;
    void* avcodec    = swscale ? open_lib("", "libavcodec.so") : nullptr;
    void* avformat   = avcodec ? open_lib("", "libavformat.so") : nullptr;
#elif defined(__APPLE__)
    // Named @rpath/lib<name>.<major>.dylib, and loaded in order: each finds the ones it
    // needs already there by that name.
    void* avutil     = open_lib(dir, "libavutil." RV_STR(LIBAVUTIL_VERSION_MAJOR) ".dylib");
    void* swresample = avutil ? open_lib(dir, "libswresample." RV_STR(LIBSWRESAMPLE_VERSION_MAJOR) ".dylib") : nullptr;
    void* swscale    = swresample ? open_lib(dir, "libswscale." RV_STR(LIBSWSCALE_VERSION_MAJOR) ".dylib") : nullptr;
    void* avcodec    = swscale ? open_lib(dir, "libavcodec." RV_STR(LIBAVCODEC_VERSION_MAJOR) ".dylib") : nullptr;
    void* avformat   = avcodec ? open_lib(dir, "libavformat." RV_STR(LIBAVFORMAT_VERSION_MAJOR) ".dylib") : nullptr;
#else
    // Each one's dependencies first, by full path: the loader then finds them already
    // there by SONAME, and nothing needs an rpath.
    if (!open_lib(dir, "libdrm.so.2") || !open_lib(dir, "libva.so.2") || !open_lib(dir, "libva-drm.so.2"))
        return false;
    void* avutil     = open_lib(dir, "libavutil.so." RV_STR(LIBAVUTIL_VERSION_MAJOR));
    void* swresample = avutil ? open_lib(dir, "libswresample.so." RV_STR(LIBSWRESAMPLE_VERSION_MAJOR)) : nullptr;
    void* swscale    = swresample ? open_lib(dir, "libswscale.so." RV_STR(LIBSWSCALE_VERSION_MAJOR)) : nullptr;
    void* avcodec    = swscale ? open_lib(dir, "libavcodec.so." RV_STR(LIBAVCODEC_VERSION_MAJOR)) : nullptr;
    void* avformat   = avcodec ? open_lib(dir, "libavformat.so." RV_STR(LIBAVFORMAT_VERSION_MAJOR)) : nullptr;
#endif
    if (!avformat)
        return false;
#define RV_LOAD(lib, name)                                                 \
    g_ff.name = reinterpret_cast<decltype(g_ff.name)>(symbol(lib, #name)); \
    if (!g_ff.name)                                                        \
    {                                                                      \
        g_err = "FFmpeg has no " #name;                                    \
        return false;                                                      \
    }
#define RV_U(name) RV_LOAD(avutil, name)
#define RV_C(name) RV_LOAD(avcodec, name)
#define RV_F(name) RV_LOAD(avformat, name)
#define RV_S(name) RV_LOAD(swscale, name)
#define RV_R(name) RV_LOAD(swresample, name)
    RV_AVUTIL(RV_U) RV_AVCODEC(RV_C) RV_AVFORMAT(RV_F) RV_SWSCALE(RV_S) RV_SWRESAMPLE(RV_R)
    g_ff.av_log_set_level(AV_LOG_ERROR);
    return true;
}

void say(char* err, int cap, const std::string& s)
{
    if (err && cap > 0)
    {
        const size_t n = std::min(s.size(), (size_t)cap - 1);
        std::memcpy(err, s.data(), n);
        err[n] = 0;
    }
}

std::string ff_error(int code)
{
    char buf[128] = {};
    F->av_strerror(code, buf, sizeof buf);
    return buf;
}

// The file: shared with whoever deletes it, and leaving its access time.
struct FileIn
{
#if defined(_WIN32)
    HANDLE h = INVALID_HANDLE_VALUE;
#else
    int fd = -1;
#endif
    int64_t size = 0;
    ~FileIn()
    {
#if defined(_WIN32)
        if (h != INVALID_HANDLE_VALUE)
            ::CloseHandle(h);
#else
        if (fd >= 0)
            ::close(fd);
#endif
    }
};

bool file_open(const std::string& path, FileIn& in, std::string& err)
{
#if defined(_WIN32)
    std::wstring w = widen(path);
    if (w.size() >= 240 && w.compare(0, 4, L"\\\\?\\") != 0)
    {
        // Nothing normalises a \\?\ path: a forward slash in it names nothing.
        for (wchar_t& c : w)
            if (c == L'/')
                c = L'\\';
        w = w.compare(0, 2, L"\\\\") == 0 ? L"\\\\?\\UNC\\" + w.substr(2) : L"\\\\?\\" + w;
    }
    const DWORD share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    in.h = ::CreateFileW(w.c_str(), GENERIC_READ | FILE_WRITE_ATTRIBUTES, share, nullptr, OPEN_EXISTING, 0, nullptr);
    if (in.h != INVALID_HANDLE_VALUE)
    {
        const FILETIME keep{ 0xFFFFFFFFu, 0xFFFFFFFFu };
        ::SetFileTime(in.h, nullptr, &keep, nullptr);
    }
    else
        in.h = ::CreateFileW(w.c_str(), GENERIC_READ, share, nullptr, OPEN_EXISTING, 0, nullptr);
    if (in.h == INVALID_HANDLE_VALUE)
    {
        err = "cannot open the file (error " + std::to_string(::GetLastError()) + ")";
        return false;
    }
    LARGE_INTEGER s{};
    ::GetFileSizeEx(in.h, &s);
    in.size = s.QuadPart;
    return true;
#else
#ifndef O_NOATIME
#define O_NOATIME 0
#endif
    in.fd = ::open(path.c_str(), O_RDONLY | O_CLOEXEC | O_NOATIME);
    if (in.fd < 0 && errno == EPERM)
        in.fd = ::open(path.c_str(), O_RDONLY | O_CLOEXEC);
    if (in.fd < 0)
    {
        err = std::string("cannot open the file: ") + strerror(errno);
        return false;
    }
    struct stat st;
    if (::fstat(in.fd, &st) == 0)
        in.size = (int64_t)st.st_size;
    return true;
#endif
}

int read_cb(void* opaque, uint8_t* buf, int n)
{
    FileIn* in = (FileIn*)opaque;
#if defined(_WIN32)
    DWORD got = 0;
    if (!::ReadFile(in->h, buf, (DWORD)n, &got, nullptr))
        return AVERROR(EIO);
    return got ? (int)got : AVERROR_EOF;
#else
    ssize_t got;
    do
        got = ::read(in->fd, buf, (size_t)n);
    while (got < 0 && errno == EINTR);
    return got > 0 ? (int)got : got == 0 ? AVERROR_EOF : AVERROR(EIO);
#endif
}

int64_t seek_cb(void* opaque, int64_t offset, int whence)
{
    FileIn* in = (FileIn*)opaque;
    if (whence & AVSEEK_SIZE)
        return in->size;
    whence &= ~AVSEEK_FORCE;
#if defined(_WIN32)
    LARGE_INTEGER to{}, now{};
    to.QuadPart = offset;
    if (!::SetFilePointerEx(in->h, to, &now, whence == SEEK_SET ? FILE_BEGIN : whence == SEEK_CUR ? FILE_CURRENT : FILE_END))
        return AVERROR(EIO);
    return now.QuadPart;
#else
    const off_t r = ::lseek(in->fd, (off_t)offset, whence);
    return r < 0 ? AVERROR(EIO) : (int64_t)r;
#endif
}

// The GPU route here: D3D11VA on Windows, VideoToolbox on the Mac, VA-API on Linux.
#if defined(_WIN32)
constexpr AVPixelFormat  kGpuFormat = AV_PIX_FMT_D3D11;
constexpr AVHWDeviceType kGpuDevice = AV_HWDEVICE_TYPE_D3D11VA;
#elif defined(__ANDROID__)
constexpr AVPixelFormat  kGpuFormat = AV_PIX_FMT_MEDIACODEC;
constexpr AVHWDeviceType kGpuDevice = AV_HWDEVICE_TYPE_MEDIACODEC;
#elif defined(__APPLE__)
constexpr AVPixelFormat  kGpuFormat = AV_PIX_FMT_VIDEOTOOLBOX;
constexpr AVHWDeviceType kGpuDevice = AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
#else
constexpr AVPixelFormat  kGpuFormat = AV_PIX_FMT_VAAPI;
constexpr AVHWDeviceType kGpuDevice = AV_HWDEVICE_TYPE_VAAPI;
#endif
constexpr int kExtraSurfaces = 10;   // beyond the decoder's own need: the queue, what is shown

// The decoder that drives the hardware for `id`, where it is one of its own (Android's
// <codec>_mediacodec); null where the software decoder's hwaccel is.
const char* hw_decoder_name(AVCodecID id)
{
#if defined(__ANDROID__)
    switch (id)
    {
    case AV_CODEC_ID_H264: return "h264_mediacodec";
    case AV_CODEC_ID_HEVC: return "hevc_mediacodec";
    case AV_CODEC_ID_VP9: return "vp9_mediacodec";
    case AV_CODEC_ID_AV1: return "av1_mediacodec";
    case AV_CODEC_ID_MPEG2VIDEO: return "mpeg2_mediacodec";
    case AV_CODEC_ID_MPEG4: return "mpeg4_mediacodec";
    default: return nullptr;
    }
#else
    (void)id;
    return nullptr;
#endif
}

AVPixelFormat choose_format(AVCodecContext*, const AVPixelFormat* list)
{
    for (const AVPixelFormat* p = list; *p != AV_PIX_FMT_NONE; ++p)
        if (*p == kGpuFormat)
            return *p;
    // No hardware for this one: the decoder's first software format.
    for (const AVPixelFormat* p = list; *p != AV_PIX_FMT_NONE; ++p)
        if (*p != AV_PIX_FMT_D3D11 && *p != AV_PIX_FMT_D3D11VA_VLD && *p != AV_PIX_FMT_VAAPI && *p != AV_PIX_FMT_DXVA2_VLD &&
            *p != AV_PIX_FMT_VIDEOTOOLBOX && *p != AV_PIX_FMT_MEDIACODEC)
            return *p;
    return list[0];
}

// Which matrix made a picture's colours: 0 BT.601, 1 BT.709, 2 BT.2020.
int matrix_of(const AVFrame* f)
{
    switch (f->colorspace)
    {
    case AVCOL_SPC_BT709: return 1;
    case AVCOL_SPC_BT2020_NCL:
    case AVCOL_SPC_BT2020_CL: return 2;
    case AVCOL_SPC_BT470BG:
    case AVCOL_SPC_SMPTE170M: return 0;
    default: return f->height >= 720 ? 1 : 0;
    }
}

// 0 SDR, 1 PQ, 2 HLG.
int transfer_of(const AVFrame* f)
{
    return f->color_trc == AVCOL_TRC_SMPTE2084 ? 1 : f->color_trc == AVCOL_TRC_ARIB_STD_B67 ? 2 : 0;
}

} // namespace

extern "C" {

struct rv_info
{
    double duration, start_time, frame_dur;
    int    rotation, disp_w, disp_h, has_audio, hdr;
};

struct rv_file
{
    FileIn*          in    = nullptr;
    AVIOContext*     avio  = nullptr;
    AVFormatContext* fmt   = nullptr;
    AVCodecContext*  vctx  = nullptr;
    AVCodecContext*  actx  = nullptr;
    SwsContext*      sws   = nullptr;
    SwrContext*      swr   = nullptr;
    AVFrame*         frame = nullptr;
    AVPacket*        pkt   = nullptr;
    AVBufferRef*     gpu   = nullptr;   // the device the GPU decodes on, when one was given
    int              vs = -1, as = -1, rate = 0, threads = 0;
    bool             on_gpu = false;
    double           start_time = 0.0;
    std::vector<float> pcm;
};

// Loads FFmpeg from the first of `dirs` (UTF-8 folders, one a line) that has it, once:
// 1 when one did. Later calls answer what the first found.
int rv_load(const char* dirs, char* err, int cap)
{
    std::lock_guard<std::mutex> lk(g_mu);
    if (!g_tried)
    {
        g_tried = true;
        std::string all = dirs ? dirs : "", first_err;
        size_t      at  = 0;
        while (!g_ok && at <= all.size())
        {
            size_t end = all.find('\n', at);
            if (end == std::string::npos)
                end = all.size();
            const std::string dir = all.substr(at, end - at);
            at = end + 1;
            if (dir.empty())
                continue;
            g_ok = load(dir);
            if (!g_ok && first_err.empty())
                first_err = g_err;
        }
        if (!g_ok && !first_err.empty())
            g_err = first_err;
        if (g_ok)
            F = &g_ff;
    }
    if (!g_ok)
        say(err, cap, g_err);
    return g_ok ? 1 : 0;
}

void rv_close(rv_file* v)
{
    if (!v)
        return;
    if (v->vctx)
        F->avcodec_free_context(&v->vctx);
    if (v->actx)
        F->avcodec_free_context(&v->actx);
    if (v->sws)
        F->sws_freeContext(v->sws);
    if (v->swr)
        F->swr_free(&v->swr);
    if (v->frame)
        F->av_frame_free(&v->frame);
    if (v->pkt)
        F->av_packet_free(&v->pkt);
    if (v->gpu)
        F->av_buffer_unref(&v->gpu);
    if (v->fmt)
        F->avformat_close_input(&v->fmt);
    if (v->avio)
    {
        F->av_free(v->avio->buffer);
        F->avio_context_free(&v->avio);
    }
    delete v->in;
    delete v;
}

// The video's decoder, made (again): on the GPU when asked, when a device was given and
// when the format has hardware for it, else on the CPU. FFmpeg's answer, or AVERROR_DECODER_NOT_FOUND.
static int open_decoder(rv_file* v, bool gpu)
{
    const AVStream* st = v->fmt->streams[v->vs];
    if (v->vctx)
        F->avcodec_free_context(&v->vctx);
    v->on_gpu            = false;
    const AVCodec* codec = nullptr;
    if (gpu && v->gpu)
    {
        // FFmpeg's own AV1 decoder is the one that drives the GPU; the default is dav1d. On
        // Android the hardware is a decoder of its own (h264_mediacodec, ...).
        const char* own = hw_decoder_name(st->codecpar->codec_id);
        codec = own                                         ? F->avcodec_find_decoder_by_name(own)
                : st->codecpar->codec_id == AV_CODEC_ID_AV1 ? F->avcodec_find_decoder_by_name("av1")
                                                            : F->avcodec_find_decoder(st->codecpar->codec_id);
        gpu   = false;
        for (int i = 0; codec; ++i)
        {
            const AVCodecHWConfig* c = F->avcodec_get_hw_config(codec, i);
            if (!c)
                break;
            if (c->device_type == kGpuDevice && (c->methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX))
                gpu = true;
        }
    }
    else
        gpu = false;
    if (!gpu)
        codec = F->avcodec_find_decoder(st->codecpar->codec_id);
    if (!codec)
        return AVERROR_DECODER_NOT_FOUND;
    v->vctx = F->avcodec_alloc_context3(codec);
    F->avcodec_parameters_to_context(v->vctx, st->codecpar);
    v->vctx->pkt_timebase = st->time_base;
    if (gpu)
    {
        v->vctx->hw_device_ctx   = F->av_buffer_ref(v->gpu);
        v->vctx->get_format      = &choose_format;
        v->vctx->extra_hw_frames = kExtraSurfaces;
    }
    else
    {
        v->vctx->thread_count = v->threads;
        if (v->threads != 1)
            v->vctx->thread_type = FF_THREAD_FRAME | FF_THREAD_SLICE;
    }
    const int r = F->avcodec_open2(v->vctx, codec, nullptr);
    if (r < 0 && gpu)
        return open_decoder(v, false);
    v->on_gpu = r >= 0 && gpu;
    return r;
}

// Opens `path` (UTF-8) and its video decoder: on the GPU when `gpu` (a device of
// rv_gpu_device_*(), which stays the caller's) is given and can, else on the CPU, `threads`
// of them (0: as many as there are cores). Null with `err` said when it cannot.
rv_file* rv_open(const char* path, int threads, void* gpu, char* err, int cap)
{
    if (!F)
    {
        say(err, cap, "FFmpeg is not available");
        return nullptr;
    }
    rv_file*    v = new rv_file();
    std::string e;
    v->in = new FileIn();
    if (!file_open(path, *v->in, e))
    {
        say(err, cap, e);
        rv_close(v);
        return nullptr;
    }
    const int size = 1 << 17;
    uint8_t*  buf  = (uint8_t*)F->av_malloc((size_t)size);
    v->avio        = F->avio_alloc_context(buf, size, 0, v->in, &read_cb, nullptr, &seek_cb);
    v->fmt         = F->avformat_alloc_context();
    v->fmt->pb     = v->avio;
    v->fmt->max_analyze_duration = AV_TIME_BASE;   // a second of looking, at most
    v->fmt->probesize            = 2 * 1024 * 1024;
    int r = F->avformat_open_input(&v->fmt, path, nullptr, nullptr);
    if (r >= 0)
        r = F->avformat_find_stream_info(v->fmt, nullptr);
    if (r < 0)
    {
        say(err, cap, "not a video that can be read (" + ff_error(r) + ")");
        rv_close(v);
        return nullptr;
    }
    v->vs = F->av_find_best_stream(v->fmt, AVMEDIA_TYPE_VIDEO, -1, -1, nullptr, 0);
    if (v->vs < 0)
    {
        say(err, cap, "no video in the file");
        rv_close(v);
        return nullptr;
    }
    v->as = F->av_find_best_stream(v->fmt, AVMEDIA_TYPE_AUDIO, -1, v->vs, nullptr, 0);
    for (unsigned i = 0; i < v->fmt->nb_streams; ++i)
        v->fmt->streams[i]->discard = (int)i == v->vs ? AVDISCARD_DEFAULT : AVDISCARD_ALL;
    const AVStream* st = v->fmt->streams[v->vs];
    v->start_time      = st->start_time != AV_NOPTS_VALUE ? st->start_time * av_q2d(st->time_base) : 0.0;
    v->threads = threads;
    if (gpu)
        v->gpu = F->av_buffer_ref((AVBufferRef*)gpu);
    r = open_decoder(v, true);
    if (r < 0)
    {
        say(err, cap, r == AVERROR_DECODER_NOT_FOUND ? std::string("no decoder for this video's format")
                                                      : "the decoder would not open (" + ff_error(r) + ")");
        rv_close(v);
        return nullptr;
    }
    v->frame = F->av_frame_alloc();
    v->pkt   = F->av_packet_alloc();
    return v;
}

// Whether the decoder open now is the GPU's.
int rv_on_gpu(const rv_file* v) { return v->on_gpu; }

// The decoder again, on the CPU: 1 when it opened.
int rv_use_cpu(rv_file* v) { return open_decoder(v, false) >= 0; }

void rv_get_info(rv_file* v, rv_info* out)
{
    const AVStream* st = v->fmt->streams[v->vs];
    double          dur = st->duration != AV_NOPTS_VALUE ? st->duration * av_q2d(st->time_base) : 0.0;
    if (dur <= 0.0 && v->fmt->duration != AV_NOPTS_VALUE)
        dur = (double)v->fmt->duration / AV_TIME_BASE;
    out->duration   = dur;
    out->start_time = v->start_time;
    out->frame_dur  = st->avg_frame_rate.num > 0 && st->avg_frame_rate.den > 0 ? 1.0 / av_q2d(st->avg_frame_rate) : 1.0 / 30.0;
    out->has_audio  = v->as >= 0;
    // Degrees clockwise that make the stream upright: 0, 90, 180 or 270.
    int rot = 0;
    const AVPacketSideData* sd =
        F->av_packet_side_data_get(st->codecpar->coded_side_data, st->codecpar->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    if (sd && sd->size >= 9 * 4)
    {
        const double a = -F->av_display_rotation_get((const int32_t*)sd->data);
        if (!std::isnan(a))
        {
            rot = (int)std::lround(a / 90.0) * 90 % 360;
            rot = rot < 0 ? rot + 360 : rot;
        }
    }
    out->rotation = rot;
    // The upright size, sample aspect ratio applied.
    int w = st->codecpar->width, h = st->codecpar->height;
    const AVRational sar = st->sample_aspect_ratio.num > 0 ? st->sample_aspect_ratio : st->codecpar->sample_aspect_ratio;
    if (sar.num > 0 && sar.den > 0 && sar.num != sar.den)
        w = (int)std::lround((double)w * sar.num / sar.den);
    if (rot % 180)
        std::swap(w, h);
    out->disp_w = w;
    out->disp_h = h;
    out->hdr    = st->codecpar->color_trc == AVCOL_TRC_SMPTE2084 || st->codecpar->color_trc == AVCOL_TRC_ARIB_STD_B67;
}

// The next packet: 1 the video's, 2 the sound's, 0 another stream's (let go already), -1
// the end of the file, -2 a read error.
int rv_read(rv_file* v)
{
    const int r = F->av_read_frame(v->fmt, v->pkt);
    if (r < 0)
        return r == AVERROR_EOF ? -1 : -2;
    if (v->pkt->stream_index == v->vs)
        return 1;
    if (v->pkt->stream_index == v->as && v->actx)
        return 2;
    F->av_packet_unref(v->pkt);
    return 0;
}

// The packet read to the video decoder (and let go), or with `flush` the end of the
// stream; FFmpeg's answer.
int rv_send_video(rv_file* v, int flush)
{
    const int r = F->avcodec_send_packet(v->vctx, flush ? nullptr : v->pkt);
    if (!flush)
        F->av_packet_unref(v->pkt);
    return r;
}

// A decoded picture, held until rv_scale() or the next call: 1 when there is one. Its
// time in seconds from the stream's start (NAN when it has none), its duration (0 when
// unknown), its transfer: 0 SDR, 1 PQ, 2 HLG, and whether it is the GPU's (rv_surface() or
// rv_take_frame() then, not rv_scale()).
int rv_receive_video(rv_file* v, double* pts, double* dur, int* hdr, int* w, int* h, int* gpu)
{
    F->av_frame_unref(v->frame);
    if (F->avcodec_receive_frame(v->vctx, v->frame) < 0)
        return 0;
    const AVStream* st = v->fmt->streams[v->vs];
    const int64_t   ts = v->frame->best_effort_timestamp != AV_NOPTS_VALUE ? v->frame->best_effort_timestamp : v->frame->pts;
    *pts = ts != AV_NOPTS_VALUE ? ts * av_q2d(st->time_base) - v->start_time : NAN;
    *dur = v->frame->duration > 0 ? v->frame->duration * av_q2d(st->time_base) : 0.0;
    *hdr = transfer_of(v->frame);
    *w   = v->frame->width;
    *h   = v->frame->height;
    *gpu = v->frame->format == kGpuFormat;
    return 1;
}

//-----------------------------------------------------------------------------
// The GPU's pictures
//-----------------------------------------------------------------------------

void* rv_gpu_device_ref(void* dev) { return F->av_buffer_ref((AVBufferRef*)dev); }
void  rv_gpu_device_free(void* dev)
{
    AVBufferRef* r = (AVBufferRef*)dev;
    F->av_buffer_unref(&r);
}

#if defined(_WIN32)

// FFmpeg's device over an ID3D11Device, whose reference it takes (and lets go of when this
// fails). Null when it cannot.
void* rv_gpu_device_d3d11(void* device)
{
    AVBufferRef* ref = F ? F->av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_D3D11VA) : nullptr;
    if (!ref)
    {
        ((ID3D11Device*)device)->Release();
        return nullptr;
    }
    ((AVD3D11VADeviceContext*)((AVHWDeviceContext*)ref->data)->hwctx)->device = (ID3D11Device*)device;
    if (F->av_hwdevice_ctx_init(ref) < 0)
        F->av_buffer_unref(&ref);
    return ref;
}

struct rv_d3d11
{
    void *device, *context;      // the decoders' ID3D11Device and its ID3D11DeviceContext
    void (*lock)(void*);         // FFmpeg's, around every use of the context
    void (*unlock)(void*);
    void* lock_ctx;
    void* texture;               // the ID3D11Texture2D array, and the picture's slice
    uint32_t slice;
    int32_t  left, top, right, bottom;   // the picture in it: the surface is aligned up
    int32_t  matrix, full, transfer;
};

// The picture received, as a surface of the decoder's: 1 when it is one. Valid until the
// next rv_receive_*() on this file.
int rv_surface(const rv_file* v, rv_d3d11* out)
{
    const AVFrame* f = v->frame;
    if (f->format != kGpuFormat || !f->hw_frames_ctx || !f->data[0])
        return 0;
    const AVD3D11VADeviceContext* d =
        (const AVD3D11VADeviceContext*)((AVHWFramesContext*)f->hw_frames_ctx->data)->device_ctx->hwctx;
    *out = rv_d3d11{ d->device, d->device_context, d->lock, d->unlock, d->lock_ctx, f->data[0], (uint32_t)(intptr_t)f->data[1],
                     (int32_t)f->crop_left, (int32_t)f->crop_top, (int32_t)f->width - (int32_t)f->crop_right,
                     (int32_t)f->height - (int32_t)f->crop_bottom, matrix_of(f), f->color_range == AVCOL_RANGE_JPEG, transfer_of(f) };
    return 1;
}

#elif defined(__APPLE__)

// A VideoToolbox device. Null with none.
void* rv_gpu_device_videotoolbox(void)
{
    AVBufferRef* ref = nullptr;
    if (!F || F->av_hwdevice_ctx_create(&ref, AV_HWDEVICE_TYPE_VIDEOTOOLBOX, nullptr, nullptr, 0) < 0)
        return nullptr;
    return ref;
}

// The picture received, taken out of the file: rv_frame_free() lets it go, on any thread.
void* rv_take_frame(rv_file* v)
{
    AVFrame* f = F->av_frame_alloc();
    if (f)
        F->av_frame_move_ref(f, v->frame);
    return f;
}

void rv_frame_free(void* frame)
{
    AVFrame* f = (AVFrame*)frame;
    F->av_frame_free(&f);
}

struct rv_pixel_buffer
{
    void*   buffer;              // the CVPixelBufferRef, the frame's for as long as it is kept
    int32_t w, h;
    int32_t matrix, full, transfer;
};

// A taken picture's CVPixelBuffer: 1 when it has one.
int rv_pixel_buffer_of(const void* frame, rv_pixel_buffer* out)
{
    const AVFrame* f = (const AVFrame*)frame;
    if (f->format != AV_PIX_FMT_VIDEOTOOLBOX || !f->data[3])
        return 0;
    *out = rv_pixel_buffer{ f->data[3], f->width, f->height, matrix_of(f), f->color_range == AVCOL_RANGE_JPEG, transfer_of(f) };
    return 1;
}

#elif defined(__ANDROID__)

// A MediaCodec device that renders into `window` (an ANativeWindow, an image reader's):
// one a file, as each decoder has a window of its own. Null when it cannot.
void* rv_gpu_device_mediacodec(void* window)
{
    AVBufferRef* ref = F ? F->av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_MEDIACODEC) : nullptr;
    if (!ref)
        return nullptr;
    ((AVMediaCodecDeviceContext*)((AVHWDeviceContext*)ref->data)->hwctx)->native_window = window;
    if (F->av_hwdevice_ctx_init(ref) < 0)
        F->av_buffer_unref(&ref);
    return ref;
}

// The picture received, taken out of the file: rv_frame_free() lets it go, on any thread.
void* rv_take_frame(rv_file* v)
{
    AVFrame* f = F->av_frame_alloc();
    if (f)
        F->av_frame_move_ref(f, v->frame);
    return f;
}

void rv_frame_free(void* frame)
{
    AVFrame* f = (AVFrame*)frame;
    F->av_frame_free(&f);
}

// A taken MediaCodec picture to its window, once: 1 when it went (its image then comes to
// the reader).
int rv_mediacodec_render(void* frame)
{
    AVFrame* f = (AVFrame*)frame;
    if (f->format != AV_PIX_FMT_MEDIACODEC || !f->data[3])
        return 0;
    const int ok = F->av_mediacodec_release_buffer((AVMediaCodecBuffer*)f->data[3], 1) >= 0;
    f->data[3]   = nullptr;   // released: not again
    return ok;
}

#else

// A VA-API device, the system's own choice of one. Null with none.
void* rv_gpu_device_vaapi(void)
{
    AVBufferRef* ref = nullptr;
    if (!F || F->av_hwdevice_ctx_create(&ref, AV_HWDEVICE_TYPE_VAAPI, nullptr, nullptr, 0) < 0)
        return nullptr;
    return ref;
}

// The picture received, taken out of the file: rv_frame_free() lets it go, on any thread.
void* rv_take_frame(rv_file* v)
{
    AVFrame* f = F->av_frame_alloc();
    if (f)
        F->av_frame_move_ref(f, v->frame);
    return f;
}

void rv_frame_free(void* frame)
{
    AVFrame* f = (AVFrame*)frame;
    F->av_frame_free(&f);
}

struct rv_dmabuf
{
    int32_t  fd[2];              // the luma's, the chroma's: the mapping's own
    uint32_t offset[2], pitch[2];
    int32_t  ten;                // 10 bits in 16 (P010), else 8 (NV12)
    int32_t  w, h;
    int32_t  matrix, full, transfer;
};

// A taken picture's planes as DMABUFs, for as long as what this answers is kept (a frame
// too: rv_frame_free()). Null when they cannot be had, or are laid out some other way.
void* rv_map_dmabuf(const void* frame, rv_dmabuf* out)
{
    const AVFrame* f   = (const AVFrame*)frame;
    AVFrame*       drm = F->av_frame_alloc();
    if (!drm)
        return nullptr;
    drm->format = AV_PIX_FMT_DRM_PRIME;
    if (F->av_hwframe_map(drm, f, AV_HWFRAME_MAP_READ) < 0)
    {
        F->av_frame_free(&drm);
        return nullptr;
    }
    const AVDRMFrameDescriptor* d = (const AVDRMFrameDescriptor*)drm->data[0];
    auto fourcc = [](char a, char b, char c, char e) {
        return (uint32_t)(uint8_t)a | (uint32_t)(uint8_t)b << 8 | (uint32_t)(uint8_t)c << 16 | (uint32_t)(uint8_t)e << 24;
    };
    // NV12 / P010: one layer of two planes, or a layer for each.
    const bool two = d->nb_layers >= 2;
    if (d->nb_layers < 1 || d->layers[0].nb_planes < (two ? 1 : 2) || (two && d->layers[1].nb_planes < 1))
    {
        F->av_frame_free(&drm);
        return nullptr;
    }
    const AVDRMPlaneDescriptor* p[2] = { &d->layers[0].planes[0], two ? &d->layers[1].planes[0] : &d->layers[0].planes[1] };
    for (int i = 0; i < 2; ++i)
    {
        out->fd[i]     = d->objects[p[i]->object_index].fd;
        out->offset[i] = (uint32_t)p[i]->offset;
        out->pitch[i]  = (uint32_t)p[i]->pitch;
    }
    out->ten      = d->layers[0].format == fourcc('P', '0', '1', '0') || d->layers[0].format == fourcc('R', '1', '6', ' ');
    out->w        = f->width;
    out->h        = f->height;
    out->matrix   = matrix_of(f);
    out->full     = f->color_range == AVCOL_RANGE_JPEG;
    out->transfer = transfer_of(f);
    return drm;
}

#endif

// The picture received, scaled to sw x sh, as RGBA (RGB48LE when `wide`, for tone
// mapping) into `out`, rows `stride` bytes apart. `stride` leaves room after each row:
// swscale's SIMD writes whole blocks of pixels (DIL's an app's files).
int rv_scale(rv_file* v, int sw, int sh, int wide, uint8_t* out, int stride)
{
    const AVFrame* src = v->frame;
    v->sws = F->sws_getCachedContext(v->sws, src->width, src->height, (AVPixelFormat)src->format, sw, sh,
                                     wide ? AV_PIX_FMT_RGB48LE : AV_PIX_FMT_RGBA, SWS_BILINEAR, nullptr, nullptr, nullptr);
    if (!v->sws)
        return 0;
    const int matrix = matrix_of(src);
    const int space  = matrix == 1 ? SWS_CS_ITU709 : matrix == 2 ? SWS_CS_BT2020 : SWS_CS_ITU601;
    F->sws_setColorspaceDetails(v->sws, F->sws_getCoefficients(space), src->color_range == AVCOL_RANGE_JPEG,
                                F->sws_getCoefficients(SWS_CS_DEFAULT), 1, 0, 1 << 16, 1 << 16);
    uint8_t* planes[4]  = { out, nullptr, nullptr, nullptr };
    int      strides[4] = { stride, 0, 0, 0 };
    F->sws_scale(v->sws, src->data, src->linesize, 0, src->height, planes, strides);
    return 1;
}

// The sound's decoder, its output stereo float at `rate`: 1 when it opened.
int rv_open_audio(rv_file* v, int rate)
{
    if (v->actx)
        return 1;
    if (v->as < 0)
        return 0;
    const AVStream* st = v->fmt->streams[v->as];
    const AVCodec*  c  = F->avcodec_find_decoder(st->codecpar->codec_id);
    if (!c)
        return 0;
    v->actx = F->avcodec_alloc_context3(c);
    F->avcodec_parameters_to_context(v->actx, st->codecpar);
    v->actx->pkt_timebase = st->time_base;
    if (F->avcodec_open2(v->actx, c, nullptr) < 0)
    {
        F->avcodec_free_context(&v->actx);
        return 0;
    }
    if (v->actx->ch_layout.order == AV_CHANNEL_ORDER_UNSPEC)
        F->av_channel_layout_default(&v->actx->ch_layout, v->actx->ch_layout.nb_channels);
    AVChannelLayout stereo{};
    F->av_channel_layout_default(&stereo, 2);
    const int r = F->swr_alloc_set_opts2(&v->swr, &stereo, AV_SAMPLE_FMT_FLT, rate, &v->actx->ch_layout,
                                         v->actx->sample_fmt, v->actx->sample_rate, 0, nullptr);
    F->av_channel_layout_uninit(&stereo);
    if (r < 0 || F->swr_init(v->swr) < 0)
    {
        F->avcodec_free_context(&v->actx);
        if (v->swr)
            F->swr_free(&v->swr);
        return 0;
    }
    v->rate                         = rate;
    v->fmt->streams[v->as]->discard = AVDISCARD_DEFAULT;
    return 1;
}

void rv_close_audio(rv_file* v)
{
    if (v->actx)
        F->avcodec_free_context(&v->actx);
    if (v->swr)
        F->swr_free(&v->swr);
    if (v->as >= 0)
        v->fmt->streams[v->as]->discard = AVDISCARD_ALL;
}

// The packet read to the sound's decoder (and let go).
int rv_send_audio(rv_file* v)
{
    const int r = v->actx ? F->avcodec_send_packet(v->actx, v->pkt) : -1;
    F->av_packet_unref(v->pkt);
    return r;
}

// The next decoded sound, converted: its frames (stereo pairs, in `*out`, valid until the
// next call), or -1 when there is no more for now. Its time from the stream's start (NAN
// when it has none).
int rv_receive_audio(rv_file* v, const float** out, double* pts)
{
    if (!v->actx)
        return -1;
    F->av_frame_unref(v->frame);
    if (F->avcodec_receive_frame(v->actx, v->frame) < 0)
        return -1;
    const int max_out = v->frame->nb_samples * v->rate / (v->actx->sample_rate > 0 ? v->actx->sample_rate : 1) + 256;
    v->pcm.resize((size_t)max_out * 2);
    uint8_t*  o[1] = { (uint8_t*)v->pcm.data() };
    const int got  = F->swr_convert(v->swr, o, max_out, (const uint8_t* const*)v->frame->extended_data, v->frame->nb_samples);
    const int64_t   ts = v->frame->best_effort_timestamp;
    const AVStream* st = v->fmt->streams[v->as];
    *pts = ts != AV_NOPTS_VALUE ? ts * av_q2d(st->time_base) - v->start_time : NAN;
    *out = v->pcm.data();
    F->av_frame_unref(v->frame);
    return got > 0 ? got : 0;
}

// To the keyframe at or before `seconds` from the start (-1: the stream's start), both
// decoders emptied.
void rv_seek(rv_file* v, double seconds)
{
    const AVStream* st = v->fmt->streams[v->vs];
    const int64_t   ts = seconds < 0.0 ? (st->start_time != AV_NOPTS_VALUE ? st->start_time : 0)
                                       : (int64_t)((seconds + v->start_time) / av_q2d(st->time_base));
    F->av_seek_frame(v->fmt, v->vs, ts, AVSEEK_FLAG_BACKWARD);
    F->avcodec_flush_buffers(v->vctx);
    if (v->actx)
        F->avcodec_flush_buffers(v->actx);
}

// Both decoders emptied, where the file is.
void rv_flush(rv_file* v)
{
    F->avcodec_flush_buffers(v->vctx);
    if (v->actx)
        F->avcodec_flush_buffers(v->actx);
}

} // extern "C"
