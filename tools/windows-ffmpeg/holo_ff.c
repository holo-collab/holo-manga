#include "holo_ff.h"

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define COBJMACROS
#include <windows.h>
#include <d3d11.h>
#include <d3d11_1.h>
#include <dxgi1_2.h>
#ifndef D3D11_RESOURCE_MISC_SHARED_NTHANDLE
#define D3D11_RESOURCE_MISC_SHARED_NTHANDLE 0x800
#endif
#ifndef DXGI_SHARED_RESOURCE_READ
#define DXGI_SHARED_RESOURCE_READ 0x80000000L
#endif
static const GUID HOLO_IID_IDXGIResource1 = {0x30961379, 0x4609, 0x4a41, {0x99,0x8e,0x54,0xfe,0x56,0x7e,0xe0,0xc1}};
static const GUID HOLO_IID_ID3D11VideoContext1 = {0xa7f026da, 0xa5f8, 0x4487, {0xa5,0x64,0x15,0xe3,0x43,0x57,0x65,0x1e}};
#endif

#include <libavcodec/avcodec.h>
#include <libavcodec/bsf.h>
#include <libavformat/avformat.h>
#include <libavutil/channel_layout.h>
#include <libavutil/dict.h>
#include <libavutil/display.h>
#include <libavutil/error.h>
#include <libavutil/frame.h>
#include <libavutil/hwcontext.h>
#ifdef _WIN32
#include <libavutil/hwcontext_d3d11va.h>
#elif defined(__APPLE__)
#include <CoreFoundation/CoreFoundation.h>
#include <CoreMedia/CoreMedia.h>
#include <CoreVideo/CoreVideo.h>
#include <IOSurface/IOSurfaceRef.h>
#include <TargetConditionals.h>
#include <VideoToolbox/VideoToolbox.h>
#include <pthread.h>
#elif defined(__ANDROID__)
#include <jni.h>
#include <libavcodec/jni.h>
#include <libavcodec/mediacodec.h>
#include <libavutil/opt.h>
#elif defined(__linux__) && !defined(__ANDROID__)
#include <dlfcn.h>
#include <unistd.h>
#include <ffnvcodec/dynlink_cuda.h>
#ifndef CUDA_VERSION
#define CUDA_VERSION 10000
#endif
#include <libavutil/hwcontext_cuda.h>
#include <libavutil/hwcontext_vaapi.h>
#include <va/va.h>
#include <va/va_drmcommon.h>
#endif
#include <libavutil/imgutils.h>
#include <libavutil/log.h>
#include <libavutil/mathematics.h>
#include <libavutil/mem.h>
#include <libavutil/pixdesc.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>

#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef _WIN32
typedef long LONG;
#endif

#define MAX_AUDIO_TRACKS 64
#define MAX_SUB_TRACKS   64
#define MAX_ATTACHMENTS  128

typedef struct {
    int32_t stream_idx;
    int32_t id;
    int32_t is_default;
    int32_t is_ass;
    int32_t is_bitmap;
    AVCodecContext* sdec;
    char lang[16];
    char title[128];
    char codec[32];
} TrackSlot;

typedef struct {
    char name[256];
    const uint8_t* data;
    int32_t len;
} AttachSlot;

#ifdef __APPLE__
#define VT_AV1_Q_CAP 16
typedef struct {
    CVPixelBufferRef cv;
    int64_t pts;
} VtAv1Slot;

typedef struct {
    VTDecompressionSessionRef session;
    CMVideoFormatDescriptionRef fmt_desc;
    pthread_mutex_t lock;
    int lock_init;
    VtAv1Slot q[VT_AV1_Q_CAP];
    int q_head;
    int q_tail;
    int q_len;
    OSStatus last_err;
    int active;
    int bpc;
} AppleVtAv1;
#endif

struct HoloFf {
    volatile LONG aborted;
    AVFormatContext* fmt;
    int audio_only;

    int video_idx;
    int video_is_av1;
    AVCodecContext* vdec;
    AVBufferRef* hw_device_ctx;
    enum AVPixelFormat hw_pix_fmt;
    int hwaccel_active;
    volatile LONG d3d11_zero_copy;
    int hw_frames_decoded;
    int hw_fallback_tried;
    int hw_recover_count;
    char video_codec[32];

    TrackSlot audio_tracks[MAX_AUDIO_TRACKS];
    int num_audio;
    int selected_audio_id;
    int selected_audio_idx;
    AVCodecContext* adec;
    SwrContext* swr;
    int swr_rate;
    int swr_fmt;
    AVChannelLayout swr_ch;
    int swr_init;

    TrackSlot sub_tracks[MAX_SUB_TRACKS];
    int num_sub;
    int selected_sub_id;

    AttachSlot attachments[MAX_ATTACHMENTS];
    int num_attachments;

    AVPacket* pkt;
    AVFrame* vframe;
    AVFrame* hw_sw_frame;
    AVFrame* sw_frame;
    AVFrame* aframe;
    struct SwsContext* sws;
    int sws_w, sws_h, sws_src_fmt, sws_dst_fmt;

    float* pcm_buf;
    int pcm_cap_floats;

    uint8_t* pkt_buf;
    int pkt_buf_cap;

    uint8_t* sub_rgba_buf;
    int sub_rgba_cap;

    int64_t start_ms;
    int64_t start_time_us;
    int64_t last_vpts_ms;
    int64_t last_apts_ms;
    int64_t frame_dur_ms;

    int flushing_v;
    int flushing_a;
    int eof_input;
    int has_buffered_av_pkt;
    AVPacket* pending_pkt;
    volatile LONG video_paused;
    int vdec_poll_skip;
#define VPKT_Q_CAP 256
    AVPacket* vpkt_q[VPKT_Q_CAP];
    int vpkt_q_head;
    int vpkt_q_tail;
    int vpkt_q_len;

#ifdef __APPLE__
    AppleVtAv1 vt_av1;
#endif
#ifdef __ANDROID__
    void* android_surface;
    int mediacodec_surface_active;
#endif

#ifdef _WIN32
#define PKT_Q_CAP 4096
#define PKT_Q_MAX_BYTES (24 * 1024 * 1024)
    int pkt_q_init;
    int use_reader_thread;
    HANDLE reader_thread;
    CRITICAL_SECTION pkt_q_cs;
    CONDITION_VARIABLE pkt_q_not_empty;
    CONDITION_VARIABLE pkt_q_not_full;
    CONDITION_VARIABLE pkt_q_cmd_done;
    AVPacket* pkt_q[PKT_Q_CAP];
    int pkt_q_head;
    int pkt_q_tail;
    int pkt_q_len;
    size_t pkt_q_bytes;
    int reader_stop;
    int reader_eof;
    int reader_err;
    char reader_err_msg[320];
    int seek_req;
    int64_t seek_target_ms;
    int seek_rc;
    uint32_t seek_req_gen;
    uint32_t seek_done_gen;
    int audio_discard_req;
    uint32_t audio_req_gen;
    uint32_t audio_done_gen;
#endif
};

static volatile LONG g_log_init_state = 0;
static volatile LONG g_log_lock = 0;
#define LOG_ERR_SLOTS 32
typedef struct {
    uint64_t tid;
    char msg[320];
} LogErrSlot;
static LogErrSlot g_log_slots[LOG_ERR_SLOTS];

static uint64_t current_tid(void) {
#ifdef _WIN32
    return (uint64_t)GetCurrentThreadId();
#else
    /* Simple stack-address fallback avoids linking pthreads if not needed; single-demuxer uses main tid */
    return 1;
#endif
}

static void lock_acquire(volatile LONG* lk) {
#ifdef _WIN32
    while (InterlockedCompareExchange(lk, 1, 0) != 0) {
        Sleep(0);
    }
#else
    while (__sync_lock_test_and_set(lk, 1) != 0) {}
#endif
}

static void lock_release(volatile LONG* lk) {
#ifdef _WIN32
    InterlockedExchange(lk, 0);
#else
    __sync_lock_release(lk);
#endif
}

static void clear_last_ff_err(void) {
    uint64_t tid = current_tid();
    lock_acquire(&g_log_lock);
    for (int i = 0; i < LOG_ERR_SLOTS; i++) {
        if (g_log_slots[i].tid == tid) {
            g_log_slots[i].msg[0] = '\0';
            break;
        }
    }
    lock_release(&g_log_lock);
}

static void copy_last_ff_err(char* dst, size_t cap) {
    if (!dst || cap == 0) return;
    dst[0] = '\0';
    uint64_t tid = current_tid();
    lock_acquire(&g_log_lock);
    for (int i = 0; i < LOG_ERR_SLOTS; i++) {
        if (g_log_slots[i].tid == tid && g_log_slots[i].msg[0] != '\0') {
            snprintf(dst, cap, "%s", g_log_slots[i].msg);
            break;
        }
    }
    lock_release(&g_log_lock);
}

static void holo_av_log_cb(void* ptr, int level, const char* fmt, va_list vl) {
    (void)ptr;
    if (level > AV_LOG_ERROR || !fmt) return;
    char line[320];
    va_list vl_copy;
    va_copy(vl_copy, vl);
    int n = vsnprintf(line, sizeof(line), fmt, vl_copy);
    va_end(vl_copy);
    if (n <= 0) return;
    size_t len = strlen(line);
    while (len > 0 && (line[len - 1] == '\r' || line[len - 1] == '\n' || line[len - 1] == ' ')) {
        line[--len] = '\0';
    }
    if (len == 0) return;
    uint64_t tid = current_tid();
    lock_acquire(&g_log_lock);
    int free_idx = -1;
    int match_idx = -1;
    for (int i = 0; i < LOG_ERR_SLOTS; i++) {
        if (g_log_slots[i].tid == tid) {
            match_idx = i;
            break;
        }
        if (free_idx < 0 && (g_log_slots[i].tid == 0 || g_log_slots[i].msg[0] == '\0')) {
            free_idx = i;
        }
    }
    int idx = (match_idx >= 0) ? match_idx : ((free_idx >= 0) ? free_idx : 0);
    g_log_slots[idx].tid = tid;
    if (g_log_slots[idx].msg[0] == '\0') {
        snprintf(g_log_slots[idx].msg, sizeof(g_log_slots[idx].msg), "%s", line);
    } else if (!strstr(g_log_slots[idx].msg, line)) {
        size_t cur = strlen(g_log_slots[idx].msg);
        if (cur + 4 < sizeof(g_log_slots[idx].msg)) {
            snprintf(g_log_slots[idx].msg + cur, sizeof(g_log_slots[idx].msg) - cur, " | %s", line);
        }
    }
    lock_release(&g_log_lock);
}

static void ensure_av_log_cb(void) {
#ifdef _WIN32
    if (InterlockedCompareExchange(&g_log_init_state, 1, 0) == 0) {
#else
    if (__sync_bool_compare_and_swap(&g_log_init_state, 0, 1)) {
#endif
        av_log_set_level(AV_LOG_ERROR);
        av_log_set_callback(holo_av_log_cb);
    }
}

static void set_err(char* err, int err_len, const char* msg) {
    if (!err || err_len <= 0) return;
    if (!msg) msg = "unknown error";
    snprintf(err, (size_t)err_len, "%s", msg);
}

static void set_av_err(char* err, int err_len, const char* prefix, int code) {
    if (!err || err_len <= 0) return;
    char buf[256];
    char last_log[320];
    av_strerror(code, buf, sizeof(buf));
    copy_last_ff_err(last_log, sizeof(last_log));
    if (last_log[0] != '\0') {
        snprintf(err, (size_t)err_len, "%s: %s (%s)", prefix, buf, last_log);
    } else {
        snprintf(err, (size_t)err_len, "%s: %s", prefix, buf);
    }
}

static void copy_str(char* dst, size_t cap, const char* src) {
    if (!dst || cap == 0) return;
    if (!src) {
        dst[0] = '\0';
        return;
    }
    snprintf(dst, cap, "%s", src);
}

static int ci_ends_with(const char* s, const char* suf) {
    if (!s || !suf) return 0;
    size_t sl = strlen(s), xl = strlen(suf);
    if (sl < xl) return 0;
    s += sl - xl;
    for (size_t i = 0; i < xl; i++) {
        if (tolower((unsigned char)s[i]) != tolower((unsigned char)suf[i])) return 0;
    }
    return 1;
}

static int ci_contains(const char* s, const char* needle) {
    if (!s || !needle || !*needle) return 0;
    size_t nl = strlen(needle);
    for (; *s; s++) {
        size_t i = 0;
        while (i < nl && s[i] && tolower((unsigned char)s[i]) == tolower((unsigned char)needle[i])) i++;
        if (i == nl) return 1;
    }
    return 0;
}

static int interrupt_cb(void* opaque) {
    HoloFf* ctx = (HoloFf*)opaque;
    if (!ctx) return 0;
#ifdef _WIN32
    return InterlockedCompareExchange(&ctx->aborted, 0, 0) != 0;
#else
    return __atomic_load_n(&ctx->aborted, __ATOMIC_SEQ_CST) != 0;
#endif
}

const char* holo_ff_version(void) {
#ifdef _WIN32
    return "HOLO-FFMPEG-LGPL -Dgpl=false ffmpeg-7.1.1 d3d11va";
#elif defined(__APPLE__)
    return "HOLO-FFMPEG-LGPL -Dgpl=false ffmpeg-7.1.1 videotoolbox";
#elif defined(__ANDROID__)
    return "HOLO-FFMPEG-LGPL -Dgpl=false ffmpeg-7.1.1 mediacodec";
#elif defined(__linux__)
    return "HOLO-FFMPEG-LGPL -Dgpl=false ffmpeg-7.1.1 nvdec+vaapi";
#else
    return "HOLO-FFMPEG-LGPL -Dgpl=false ffmpeg-7.1.1";
#endif
}

int holo_ff_set_java_vm(void* vm) {
#ifdef __ANDROID__
    if (!vm) return -1;
    return av_jni_set_java_vm(vm, NULL);
#else
    (void)vm;
    return 0;
#endif
}

static void free_swr(HoloFf* ctx) {
    if (ctx->swr) {
        swr_free(&ctx->swr);
    }
    if (ctx->swr_init) {
        av_channel_layout_uninit(&ctx->swr_ch);
        ctx->swr_init = 0;
    }
}

static int hwdec_disabled(void) {
    const char* v = getenv("HOLO_HWDEC");
    if (!v || !*v) return 0;
    return strcmp(v, "0") == 0 || strcmp(v, "no") == 0 || strcmp(v, "off") == 0 || strcmp(v, "false") == 0;
}

static int codecpar_bpc(const AVCodecParameters* par) {
    if (!par) return 8;
    const AVPixFmtDescriptor* desc = av_pix_fmt_desc_get((enum AVPixelFormat)par->format);
    if (desc && desc->nb_components > 0 && desc->comp[0].depth > 8) {
        return desc->comp[0].depth;
    }
    if ((par->codec_id == AV_CODEC_ID_HEVC && par->profile == AV_PROFILE_HEVC_MAIN_10) ||
        (par->codec_id == AV_CODEC_ID_VP9 && par->profile == AV_PROFILE_VP9_2)) {
        return 10;
    }
    return 8;
}

#ifdef _WIN32
static const GUID HOLO_DXVA2_ModeMPEG2_VLD  = {0xee27417f, 0x5e28, 0x4e65, {0xbe, 0xea, 0x1d, 0x26, 0xb5, 0x08, 0xad, 0xc9}};
static const GUID HOLO_DXVA2_ModeH264_E     = {0x1b81be68, 0xa0c7, 0x11d3, {0xb9, 0x84, 0x00, 0xc0, 0x4f, 0x2e, 0x73, 0xc5}};
static const GUID HOLO_DXVA2_ModeVC1_D      = {0x1b81bea3, 0xa0c7, 0x11d3, {0xb9, 0x84, 0x00, 0xc0, 0x4f, 0x2e, 0x73, 0xc5}};
static const GUID HOLO_DXVA2_ModeVC1_D2010  = {0x1b81bea4, 0xa0c7, 0x11d3, {0xb9, 0x84, 0x00, 0xc0, 0x4f, 0x2e, 0x73, 0xc5}};
static const GUID HOLO_DXVA2_ModeHEVC_Main  = {0x5b11d51b, 0x2f4c, 0x4452, {0xbc, 0xc3, 0x09, 0xf2, 0xa1, 0x16, 0x0c, 0xc0}};
static const GUID HOLO_DXVA2_ModeHEVC_Main10= {0x107af0e0, 0xef1a, 0x4d19, {0xab, 0xa8, 0x67, 0xa1, 0x63, 0x07, 0x3d, 0x13}};
static const GUID HOLO_DXVA2_ModeVP9_Prof0  = {0x463707f8, 0xa1d0, 0x4585, {0x87, 0x6d, 0x83, 0xaa, 0x6d, 0x60, 0xb8, 0x9e}};
static const GUID HOLO_DXVA2_ModeVP9_Prof2  = {0xa4c749ef, 0x6ecf, 0x48aa, {0x84, 0x48, 0x50, 0xa7, 0xa1, 0x16, 0x5f, 0xf7}};
static const GUID HOLO_DXVA2_ModeAV1_Prof0  = {0xb8be4ccb, 0xcf53, 0x46ba, {0x8d, 0x59, 0xd6, 0xb8, 0xa6, 0xda, 0x5d, 0x2a}};

static int d3d11_can_decode(AVBufferRef* hw_dev_ref, const AVCodecParameters* par) {
    if (!hw_dev_ref || !par || par->width <= 0 || par->height <= 0) return 0;
    int bpc = codecpar_bpc(par);
    int prof = par->profile;
    const GUID* want = NULL;
    const GUID* alt = NULL;
    DXGI_FORMAT dxgi_fmt = (bpc > 8) ? DXGI_FORMAT_P010 : DXGI_FORMAT_NV12;

    switch (par->codec_id) {
        case AV_CODEC_ID_H264:
            if (bpc > 8 || prof == AV_PROFILE_H264_HIGH_10 || prof == AV_PROFILE_H264_HIGH_10_INTRA ||
                prof == AV_PROFILE_H264_HIGH_422 || prof == AV_PROFILE_H264_HIGH_422_INTRA ||
                prof == AV_PROFILE_H264_HIGH_444 || prof == AV_PROFILE_H264_HIGH_444_PREDICTIVE ||
                prof == AV_PROFILE_H264_HIGH_444_INTRA || prof == AV_PROFILE_H264_CAVLC_444) {
                return 0;
            }
            want = &HOLO_DXVA2_ModeH264_E;
            break;
        case AV_CODEC_ID_HEVC:
            if (bpc > 10) return 0;
            if (bpc == 10 || prof == AV_PROFILE_HEVC_MAIN_10) {
                want = &HOLO_DXVA2_ModeHEVC_Main10;
                dxgi_fmt = DXGI_FORMAT_P010;
            } else if (prof == AV_PROFILE_HEVC_MAIN || prof == AV_PROFILE_HEVC_MAIN_STILL_PICTURE || prof == AV_PROFILE_UNKNOWN) {
                want = &HOLO_DXVA2_ModeHEVC_Main;
            } else {
                return 0;
            }
            break;
        case AV_CODEC_ID_VP9:
            if (bpc > 10) return 0;
            if (bpc == 10 || prof == AV_PROFILE_VP9_2) {
                want = &HOLO_DXVA2_ModeVP9_Prof2;
                dxgi_fmt = DXGI_FORMAT_P010;
            } else if (prof == AV_PROFILE_VP9_0 || prof == AV_PROFILE_UNKNOWN) {
                want = &HOLO_DXVA2_ModeVP9_Prof0;
            } else {
                return 0;
            }
            break;
        case AV_CODEC_ID_AV1:
            if (bpc > 10) return 0;
            if (prof != AV_PROFILE_AV1_MAIN && prof != AV_PROFILE_UNKNOWN) return 0;
            want = &HOLO_DXVA2_ModeAV1_Prof0;
            dxgi_fmt = (bpc > 8) ? DXGI_FORMAT_P010 : DXGI_FORMAT_NV12;
            break;
        case AV_CODEC_ID_MPEG2VIDEO:
            if (bpc > 8) return 0;
            want = &HOLO_DXVA2_ModeMPEG2_VLD;
            break;
        case AV_CODEC_ID_VC1:
        case AV_CODEC_ID_WMV3:
            if (bpc > 8) return 0;
            want = &HOLO_DXVA2_ModeVC1_D2010;
            alt = &HOLO_DXVA2_ModeVC1_D;
            break;
        default:
            return 0;
    }

    AVHWDeviceContext* dev_ctx = (AVHWDeviceContext*)hw_dev_ref->data;
    if (!dev_ctx || !dev_ctx->hwctx) return 0;
    AVD3D11VADeviceContext* d3d = (AVD3D11VADeviceContext*)dev_ctx->hwctx;
    if (!d3d->video_device) return 0;

    UINT count = ID3D11VideoDevice_GetVideoDecoderProfileCount(d3d->video_device);
    GUID matched = {0};
    int found = 0;
    for (UINT i = 0; i < count; i++) {
        GUID g;
        if (SUCCEEDED(ID3D11VideoDevice_GetVideoDecoderProfile(d3d->video_device, i, &g))) {
            if (memcmp(&g, want, sizeof(GUID)) == 0 || (alt && memcmp(&g, alt, sizeof(GUID)) == 0)) {
                matched = g;
                found = 1;
                if (memcmp(&g, want, sizeof(GUID)) == 0) break;
            }
        }
    }
    if (!found) return 0;

    BOOL fmt_ok = FALSE;
    if (FAILED(ID3D11VideoDevice_CheckVideoDecoderFormat(d3d->video_device, &matched, dxgi_fmt, &fmt_ok)) || !fmt_ok) {
        return 0;
    }

    D3D11_VIDEO_DECODER_DESC desc;
    memset(&desc, 0, sizeof(desc));
    desc.Guid = matched;
    desc.SampleWidth = (UINT)par->width;
    desc.SampleHeight = (UINT)par->height;
    desc.OutputFormat = dxgi_fmt;
    UINT cfg_count = 0;
    if (FAILED(ID3D11VideoDevice_GetVideoDecoderConfigCount(d3d->video_device, &desc, &cfg_count)) || cfg_count == 0) {
        return 0;
    }
    return 1;
}

static enum AVPixelFormat select_d3d11_format(AVCodecContext* avctx, const enum AVPixelFormat* pix_fmts) {
    (void)avctx;
    const enum AVPixelFormat* p;
    for (p = pix_fmts; *p != AV_PIX_FMT_NONE; p++) {
        if (*p == AV_PIX_FMT_D3D11) return *p;
    }
    for (p = pix_fmts; *p != AV_PIX_FMT_NONE; p++) {
        const AVPixFmtDescriptor* d = av_pix_fmt_desc_get(*p);
        if (!d || !(d->flags & AV_PIX_FMT_FLAG_HWACCEL)) return *p;
    }
    return AV_PIX_FMT_NONE;
}
#else
static int unix_codec_hw_candidate(const AVCodecParameters* par) {
    if (!par || par->width <= 0 || par->height <= 0) return 0;
    int bpc = codecpar_bpc(par);
    int prof = par->profile;
    switch (par->codec_id) {
        case AV_CODEC_ID_H264:
            if (bpc > 8 || prof == AV_PROFILE_H264_HIGH_10 || prof == AV_PROFILE_H264_HIGH_10_INTRA ||
                prof == AV_PROFILE_H264_HIGH_422 || prof == AV_PROFILE_H264_HIGH_422_INTRA ||
                prof == AV_PROFILE_H264_HIGH_444 || prof == AV_PROFILE_H264_HIGH_444_PREDICTIVE ||
                prof == AV_PROFILE_H264_HIGH_444_INTRA || prof == AV_PROFILE_H264_CAVLC_444) {
                return 0;
            }
            return 1;
        case AV_CODEC_ID_HEVC:
            if (bpc > 10) return 0;
            return (prof == AV_PROFILE_HEVC_MAIN || prof == AV_PROFILE_HEVC_MAIN_10 ||
                    prof == AV_PROFILE_HEVC_MAIN_STILL_PICTURE || prof == AV_PROFILE_UNKNOWN);
        case AV_CODEC_ID_VP9:
            if (bpc > 10) return 0;
            return (prof == AV_PROFILE_VP9_0 || prof == AV_PROFILE_VP9_2 || prof == AV_PROFILE_UNKNOWN);
        case AV_CODEC_ID_AV1:
            if (bpc > 10) return 0;
            return (prof == AV_PROFILE_AV1_MAIN || prof == AV_PROFILE_UNKNOWN);
        case AV_CODEC_ID_MPEG2VIDEO:
#if defined(__linux__)
        case AV_CODEC_ID_VC1:
        case AV_CODEC_ID_WMV3:
#endif
            return bpc <= 8;
        default:
            return 0;
    }
}

static enum AVPixelFormat select_unix_hw_format(AVCodecContext* avctx, const enum AVPixelFormat* pix_fmts) {
    HoloFf* ctx = (HoloFf*)avctx->opaque;
    enum AVPixelFormat want = ctx ? ctx->hw_pix_fmt : AV_PIX_FMT_NONE;
    const enum AVPixelFormat* p;
    if (want != AV_PIX_FMT_NONE) {
        for (p = pix_fmts; *p != AV_PIX_FMT_NONE; p++) {
            if (*p == want) return *p;
        }
    }
    // FFmpeg's built-in `av1` decoder has no software fallback (rav1d handles SW AV1 in Rust),
    // so fail get_format to trigger `try_fallback_sw_video()` cleanly.
    if (avctx->codec_id == AV_CODEC_ID_AV1) {
        return AV_PIX_FMT_NONE;
    }
    for (p = pix_fmts; *p != AV_PIX_FMT_NONE; p++) {
        const AVPixFmtDescriptor* d = av_pix_fmt_desc_get(*p);
        if (!d || !(d->flags & AV_PIX_FMT_FLAG_HWACCEL)) return *p;
    }
    return AV_PIX_FMT_NONE;
}
#endif

#ifdef __ANDROID__
static const char* android_mediacodec_name(enum AVCodecID id) {
    switch (id) {
        case AV_CODEC_ID_H264:  return "h264_mediacodec";
        case AV_CODEC_ID_HEVC:  return "hevc_mediacodec";
        case AV_CODEC_ID_VP9:   return "vp9_mediacodec";
        case AV_CODEC_ID_VP8:   return "vp8_mediacodec";
        case AV_CODEC_ID_AV1:   return "av1_mediacodec";
        case AV_CODEC_ID_MPEG4: return "mpeg4_mediacodec";
        default: return NULL;
    }
}

static void* android_new_global_ref(void* obj) {
    if (!obj) return NULL;
    JavaVM* vm = (JavaVM*)av_jni_get_java_vm(NULL);
    if (!vm) return NULL;
    JNIEnv* env = NULL;
    int detach = 0;
    jint rc = (*vm)->GetEnv(vm, (void**)&env, JNI_VERSION_1_6);
    if (rc == JNI_EDETACHED) {
        if ((*vm)->AttachCurrentThread(vm, &env, NULL) != JNI_OK || !env) return NULL;
        detach = 1;
    } else if (rc != JNI_OK || !env) {
        return NULL;
    }
    jobject gref = (*env)->NewGlobalRef(env, (jobject)obj);
    if (detach) (*vm)->DetachCurrentThread(vm);
    return (void*)gref;
}

static void android_delete_global_ref(void** slot) {
    if (!slot || !*slot) return;
    jobject gref = (jobject)*slot;
    *slot = NULL;
    JavaVM* vm = (JavaVM*)av_jni_get_java_vm(NULL);
    if (!vm) return;
    JNIEnv* env = NULL;
    int detach = 0;
    jint rc = (*vm)->GetEnv(vm, (void**)&env, JNI_VERSION_1_6);
    if (rc == JNI_EDETACHED) {
        if ((*vm)->AttachCurrentThread(vm, &env, NULL) != JNI_OK || !env) return;
        detach = 1;
    } else if (rc != JNI_OK || !env) {
        return;
    }
    (*env)->DeleteGlobalRef(env, gref);
    if (detach) (*vm)->DetachCurrentThread(vm);
}
static enum AVPixelFormat select_mediacodec_format(AVCodecContext* avctx, const enum AVPixelFormat* pix_fmts) {
    (void)avctx;
    for (const enum AVPixelFormat* p = pix_fmts; *p != AV_PIX_FMT_NONE; p++) {
        if (*p == AV_PIX_FMT_MEDIACODEC) return *p;
    }
    return AV_PIX_FMT_NONE;
}
#endif

static int stream_rotation_deg(const AVStream* st) {
    if (!st || !st->codecpar) return 0;
    const AVPacketSideData* sd = av_packet_side_data_get(
        st->codecpar->coded_side_data, st->codecpar->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    if (sd && sd->size >= 9 * (int)sizeof(int32_t)) {
        double theta = av_display_rotation_get((const int32_t*)sd->data);
        if (!isnan(theta)) {
            int rot = ((int)llround(-theta)) % 360;
            if (rot < 0) rot += 360;
            return ((rot + 45) / 90 * 90) % 360;
        }
    }
    return 0;
}

static void vpkt_q_flush(HoloFf* ctx) {
    if (!ctx) return;
    while (ctx->vpkt_q_len > 0) {
        AVPacket* p = ctx->vpkt_q[ctx->vpkt_q_head];
        ctx->vpkt_q[ctx->vpkt_q_head] = NULL;
        ctx->vpkt_q_head = (ctx->vpkt_q_head + 1) % VPKT_Q_CAP;
        ctx->vpkt_q_len--;
        if (p) av_packet_free(&p);
    }
    ctx->vpkt_q_head = 0;
    ctx->vpkt_q_tail = 0;
}

static void free_video_decoder(HoloFf* ctx) {
    if (!ctx || !ctx->vdec) return;
#ifdef __ANDROID__
    if (ctx->vdec->hwaccel_context) {
        av_mediacodec_default_free(ctx->vdec);
    }
    ctx->mediacodec_surface_active = 0;
#endif
    ctx->vdec_poll_skip = 0;
    avcodec_free_context(&ctx->vdec);
}

static int open_video_decoder(HoloFf* ctx, int idx, int use_hw, char* err, int err_len) {
    if (idx < 0 || (unsigned)idx >= ctx->fmt->nb_streams) return -1;
    AVStream* st = ctx->fmt->streams[idx];
    const AVCodec* dec = NULL;
#ifdef __ANDROID__
    if (use_hw) {
        const char* mc_name = android_mediacodec_name(st->codecpar->codec_id);
        if (mc_name) dec = avcodec_find_decoder_by_name(mc_name);
    }
#elif defined(__APPLE__)
    if (st->codecpar->codec_id == AV_CODEC_ID_AV1) {
        // Prefer VideoToolbox HW `av1` decoder on M3+/A17+. On macOS (separate two-level
        // dylib), use C `libdav1d` 1.5.1 for SW AV1 on M1/M2. On iOS (statically linked
        // into the same binary as Rust `rav1d` which exports `#[no_mangle] dav1d_*`),
        // never call FFmpeg's `libdav1d` wrapper — `holo_ff_open` routes SW AV1 to Rust
        // `holo-av1` (`video_is_av1 = 1`) instead.
        if (use_hw) {
            dec = avcodec_find_decoder_by_name("av1");
        } else {
#if !TARGET_OS_IPHONE
            dec = avcodec_find_decoder_by_name("libdav1d");
#endif
        }
    }
#endif
    if (!dec) {
        dec = avcodec_find_decoder(st->codecpar->codec_id);
    }
    if (!dec) {
        const char* name = avcodec_get_name(st->codecpar->codec_id);
        char msg[160];
        snprintf(msg, sizeof(msg), "no decoder for %s", name ? name : "codec");
        set_err(err, err_len, msg);
        return -1;
    }
    AVCodecContext* c = avcodec_alloc_context3(dec);
    if (!c) {
        set_err(err, err_len, "avcodec_alloc_context3 failed");
        return -1;
    }
    int r = avcodec_parameters_to_context(c, st->codecpar);
    if (r < 0) {
        avcodec_free_context(&c);
        set_av_err(err, err_len, "avcodec_parameters_to_context", r);
        return -1;
    }
    c->pkt_timebase = st->time_base;
    c->opaque = ctx;
#ifdef __ANDROID__
    int tried_surface = 0;
#endif
#ifdef _WIN32
    if (use_hw && ctx->hw_device_ctx) {
        c->hw_device_ctx = av_buffer_ref(ctx->hw_device_ctx);
        c->get_format = select_d3d11_format;
        c->extra_hw_frames = 8;
        c->thread_count = 1;
    } else
#elif defined(__ANDROID__)
    if (use_hw && dec && strstr(dec->name, "_mediacodec") != NULL) {
        av_opt_set_int(c->priv_data, "ndk_codec", 1, 0);
        c->thread_count = 1;
        if (ctx->android_surface && stream_rotation_deg(st) == 0) {
            AVMediaCodecContext* mc = av_mediacodec_alloc_context();
            if (mc) {
                if (av_mediacodec_default_init(c, mc, ctx->android_surface) == 0) {
                    c->get_format = select_mediacodec_format;
                    tried_surface = 1;
                } else {
                    av_free(mc);
                }
            }
        }
    } else
#else
    if (use_hw && ctx->hw_device_ctx && ctx->hw_pix_fmt != AV_PIX_FMT_NONE) {
        c->hw_device_ctx = av_buffer_ref(ctx->hw_device_ctx);
        c->get_format = select_unix_hw_format;
        c->extra_hw_frames = 4;
        c->thread_count = 1;
    } else
#endif
    {
#if defined(__ANDROID__) || (defined(__APPLE__) && TARGET_OS_IPHONE)
        // Cap mobile SW video decode threads to 4 so VP9 / SW fallback doesn't wake all
        // 8-10 big P-cores and double SoC power draw on 1080p 24-60fps playback.
        c->thread_count = 4;
#else
        c->thread_count = 0;
#endif
        c->thread_type = FF_THREAD_FRAME | FF_THREAD_SLICE;
    }
    r = avcodec_open2(c, dec, NULL);
#ifdef __ANDROID__
    if (r < 0 && tried_surface) {
        // Surface output configuration failed for this codec/device; retry HW ByteBuffer mode cleanly.
        av_mediacodec_default_free(c);
        avcodec_free_context(&c);
        c = avcodec_alloc_context3(dec);
        if (c && avcodec_parameters_to_context(c, st->codecpar) >= 0) {
            c->pkt_timebase = st->time_base;
            c->opaque = ctx;
            av_opt_set_int(c->priv_data, "ndk_codec", 1, 0);
            c->thread_count = 1;
            tried_surface = 0;
            r = avcodec_open2(c, dec, NULL);
        }
    }
#endif
    if (r < 0) {
#ifdef __ANDROID__
        if (c && c->hwaccel_context) {
            av_mediacodec_default_free(c);
        }
#endif
        avcodec_free_context(&c);
        set_av_err(err, err_len, "avcodec_open2", r);
        return -1;
    }
#ifdef __ANDROID__
    ctx->mediacodec_surface_active = tried_surface;
#endif
    ctx->vdec = c;
    return 0;
}

static int open_decoder_for_stream(AVFormatContext* fmt, int idx, AVCodecContext** out_dec, char* err, int err_len) {
    if (idx < 0 || (unsigned)idx >= fmt->nb_streams) return -1;
    AVStream* st = fmt->streams[idx];
    const AVCodec* dec = avcodec_find_decoder(st->codecpar->codec_id);
    if (!dec) {
        const char* name = avcodec_get_name(st->codecpar->codec_id);
        char msg[160];
        snprintf(msg, sizeof(msg), "no decoder for %s", name ? name : "codec");
        set_err(err, err_len, msg);
        return -1;
    }
    AVCodecContext* c = avcodec_alloc_context3(dec);
    if (!c) {
        set_err(err, err_len, "avcodec_alloc_context3 failed");
        return -1;
    }
    int r = avcodec_parameters_to_context(c, st->codecpar);
    if (r < 0) {
        avcodec_free_context(&c);
        set_av_err(err, err_len, "avcodec_parameters_to_context", r);
        return -1;
    }
    c->pkt_timebase = st->time_base;
    if (st->codecpar->codec_type == AVMEDIA_TYPE_VIDEO) {
#if defined(__ANDROID__) || (defined(__APPLE__) && TARGET_OS_IPHONE)
        // Cap mobile SW video decode threads to 4 so VP9 / SW fallback doesn't wake all
        // 8-10 big P-cores and double SoC power draw on 1080p 24-60fps playback.
        c->thread_count = 4;
#else
        c->thread_count = 0;
#endif
        c->thread_type = FF_THREAD_FRAME | FF_THREAD_SLICE;
    } else {
        // Audio/subtitle decoders (notably FLAC, which supports FF_THREAD_FRAME) must run
        // single-threaded so frame-threading does not delay audio ~1s behind video.
        c->thread_count = 1;
    }
    r = avcodec_open2(c, dec, NULL);
    if (r < 0) {
        avcodec_free_context(&c);
        set_av_err(err, err_len, "avcodec_open2", r);
        return -1;
    }
    *out_dec = c;
    return 0;
}

#ifdef __APPLE__
static int classify_color_space(enum AVColorSpace cs, int w, int h);
static int classify_color_trc(enum AVColorTransferCharacteristic trc);

static void apple_cv_buf_free(void* opaque, uint8_t* data) {
    (void)opaque;
    if (data) CVPixelBufferRelease((CVPixelBufferRef)data);
}

static void apple_vt_av1_drain_queue(AppleVtAv1* v) {
    if (!v || !v->lock_init) return;
    pthread_mutex_lock(&v->lock);
    while (v->q_len > 0) {
        CVPixelBufferRef cv = v->q[v->q_head].cv;
        v->q[v->q_head].cv = NULL;
        v->q_head = (v->q_head + 1) % VT_AV1_Q_CAP;
        v->q_len--;
        if (cv) CVPixelBufferRelease(cv);
    }
    v->q_head = 0;
    v->q_tail = 0;
    v->last_err = noErr;
    pthread_mutex_unlock(&v->lock);
}

static void apple_vt_av1_close(HoloFf* ctx) {
    if (!ctx) return;
    AppleVtAv1* v = &ctx->vt_av1;
    if (v->session) {
        VTDecompressionSessionWaitForAsynchronousFrames(v->session);
        VTDecompressionSessionInvalidate(v->session);
        CFRelease(v->session);
        v->session = NULL;
    }
    if (v->fmt_desc) {
        CFRelease(v->fmt_desc);
        v->fmt_desc = NULL;
    }
    apple_vt_av1_drain_queue(v);
    if (v->lock_init) {
        pthread_mutex_destroy(&v->lock);
        v->lock_init = 0;
    }
    v->active = 0;
    v->bpc = 0;
}

static void apple_vt_av1_flush(HoloFf* ctx) {
    if (!ctx || !ctx->vt_av1.active) return;
    if (ctx->vt_av1.session) {
        VTDecompressionSessionWaitForAsynchronousFrames(ctx->vt_av1.session);
    }
    apple_vt_av1_drain_queue(&ctx->vt_av1);
}

static void apple_vt_av1_drain_eof(HoloFf* ctx) {
    if (!ctx || !ctx->vt_av1.active || !ctx->vt_av1.session) return;
    VTDecompressionSessionFinishDelayedFrames(ctx->vt_av1.session);
    VTDecompressionSessionWaitForAsynchronousFrames(ctx->vt_av1.session);
}

static void apple_vt_av1_cb(void* decompressionOutputRefCon,
                            void* sourceFrameRefCon,
                            OSStatus status,
                            VTDecodeInfoFlags infoFlags,
                            CVImageBufferRef imageBuffer,
                            CMTime presentationTimeStamp,
                            CMTime presentationDuration) {
    (void)presentationTimeStamp;
    (void)presentationDuration;
    HoloFf* ctx = (HoloFf*)decompressionOutputRefCon;
    if (!ctx) return;
    AppleVtAv1* v = &ctx->vt_av1;
    pthread_mutex_lock(&v->lock);
    if (status != noErr) {
        v->last_err = status;
    } else if (imageBuffer && !(infoFlags & kVTDecodeInfo_FrameDropped)) {
        if (v->q_len >= VT_AV1_Q_CAP) {
            CVPixelBufferRef old = v->q[v->q_head].cv;
            v->q[v->q_head].cv = NULL;
            v->q_head = (v->q_head + 1) % VT_AV1_Q_CAP;
            v->q_len--;
            if (old) CVPixelBufferRelease(old);
        }
        CVPixelBufferRetain(imageBuffer);
        v->q[v->q_tail].cv = imageBuffer;
        v->q[v->q_tail].pts = (int64_t)(intptr_t)sourceFrameRefCon;
        v->q_tail = (v->q_tail + 1) % VT_AV1_Q_CAP;
        v->q_len++;
    }
    pthread_mutex_unlock(&v->lock);
}

static int apple_vt_av1_open(HoloFf* ctx, AVStream* st) {
    if (!ctx || !st || !st->codecpar) return -1;
    AVCodecParameters* par = st->codecpar;
    if (par->codec_id != AV_CODEC_ID_AV1 || par->width <= 0 || par->height <= 0) return -1;
    if (!VTIsHardwareDecodeSupported(0x61763031u /* 'av01' */)) return -1;
    // Require standard AV1CodecConfigurationRecord ('av1C', marker=1 version=1 => 0x81).
    if (!par->extradata || par->extradata_size < 4 || par->extradata[0] != 0x81) return -1;

    uint8_t flags = par->extradata[2];
    int high_bitdepth = (flags >> 6) & 1;
    int twelve_bit = (flags >> 5) & 1;
    int monochrome = (flags >> 4) & 1;
    int sub_x = (flags >> 3) & 1;
    int sub_y = (flags >> 2) & 1;
    if (twelve_bit || monochrome || !(sub_x == 1 && sub_y == 1)) {
        return -1;
    }
    int bpc = (high_bitdepth || codecpar_bpc(par) > 8) ? 10 : 8;
    int full_range = (par->color_range == AVCOL_RANGE_JPEG) ? 1 : 0;

    apple_vt_av1_close(ctx);

    CFMutableDictionaryRef atoms = CFDictionaryCreateMutable(
        kCFAllocatorDefault, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFMutableDictionaryRef exts = CFDictionaryCreateMutable(
        kCFAllocatorDefault, 5, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    if (!atoms || !exts) {
        if (atoms) CFRelease(atoms);
        if (exts) CFRelease(exts);
        return -1;
    }
    CFDataRef av1c = CFDataCreate(kCFAllocatorDefault, par->extradata, par->extradata_size);
    if (!av1c) {
        CFRelease(atoms);
        CFRelease(exts);
        return -1;
    }
    CFDictionarySetValue(atoms, CFSTR("av1C"), av1c);
    CFRelease(av1c);
    CFDictionarySetValue(exts, kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms, atoms);
    CFRelease(atoms);
    CFDictionarySetValue(exts, kCMFormatDescriptionExtension_FullRangeVideo,
                         full_range ? kCFBooleanTrue : kCFBooleanFalse);

    int cs = classify_color_space(par->color_space, par->width, par->height);
    if (cs == HOLO_FF_CS_BT2020) {
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_ColorPrimaries,
                             kCMFormatDescriptionColorPrimaries_ITU_R_2020);
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_YCbCrMatrix,
                             kCMFormatDescriptionYCbCrMatrix_ITU_R_2020);
    } else if (cs == HOLO_FF_CS_BT601) {
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_ColorPrimaries,
                             kCMFormatDescriptionColorPrimaries_SMPTE_C);
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_YCbCrMatrix,
                             kCMFormatDescriptionYCbCrMatrix_ITU_R_601_4);
    } else {
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_ColorPrimaries,
                             kCMFormatDescriptionColorPrimaries_ITU_R_709_2);
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_YCbCrMatrix,
                             kCMFormatDescriptionYCbCrMatrix_ITU_R_709_2);
    }
    int trc = classify_color_trc(par->color_trc);
    if (trc == HOLO_FF_TRC_PQ) {
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_TransferFunction,
                             kCMFormatDescriptionTransferFunction_SMPTE_ST_2084_PQ);
    } else if (trc == HOLO_FF_TRC_HLG) {
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_TransferFunction,
                             kCMFormatDescriptionTransferFunction_ITU_R_2100_HLG);
    } else {
        CFDictionarySetValue(exts, kCMFormatDescriptionExtension_TransferFunction,
                             kCMFormatDescriptionTransferFunction_ITU_R_709_2);
    }

    CMVideoFormatDescriptionRef fmt_desc = NULL;
    OSStatus st_err = CMVideoFormatDescriptionCreate(
        kCFAllocatorDefault, 0x61763031u /* 'av01' */, par->width, par->height, exts, &fmt_desc);
    CFRelease(exts);
    if (st_err != noErr || !fmt_desc) {
        if (fmt_desc) CFRelease(fmt_desc);
        return -1;
    }

    CFMutableDictionaryRef dest = CFDictionaryCreateMutable(
        kCFAllocatorDefault, 5, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    CFMutableDictionaryRef io_props = CFDictionaryCreateMutable(
        kCFAllocatorDefault, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    if (!dest || !io_props) {
        if (dest) CFRelease(dest);
        if (io_props) CFRelease(io_props);
        CFRelease(fmt_desc);
        return -1;
    }
    int32_t pix_fmt = (bpc > 8)
        ? (full_range ? (int32_t)kCVPixelFormatType_420YpCbCr10BiPlanarFullRange
                      : (int32_t)kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
        : (full_range ? (int32_t)kCVPixelFormatType_420YpCbCr8BiPlanarFullRange
                      : (int32_t)kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
    int32_t w32 = par->width;
    int32_t h32 = par->height;
    CFNumberRef pix_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &pix_fmt);
    CFNumberRef w_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &w32);
    CFNumberRef h_num = CFNumberCreate(kCFAllocatorDefault, kCFNumberSInt32Type, &h32);
    if (pix_num) { CFDictionarySetValue(dest, kCVPixelBufferPixelFormatTypeKey, pix_num); CFRelease(pix_num); }
    if (w_num) { CFDictionarySetValue(dest, kCVPixelBufferWidthKey, w_num); CFRelease(w_num); }
    if (h_num) { CFDictionarySetValue(dest, kCVPixelBufferHeightKey, h_num); CFRelease(h_num); }
    CFDictionarySetValue(dest, kCVPixelBufferMetalCompatibilityKey, kCFBooleanTrue);
    CFDictionarySetValue(dest, kCVPixelBufferIOSurfacePropertiesKey, io_props);
    CFRelease(io_props);

    CFMutableDictionaryRef spec = CFDictionaryCreateMutable(
        kCFAllocatorDefault, 2, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
#if !TARGET_OS_IPHONE
    if (spec) {
        CFDictionarySetValue(spec, kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder, kCFBooleanTrue);
    }
#endif

    pthread_mutex_init(&ctx->vt_av1.lock, NULL);
    ctx->vt_av1.lock_init = 1;
    ctx->vt_av1.q_head = 0;
    ctx->vt_av1.q_tail = 0;
    ctx->vt_av1.q_len = 0;
    ctx->vt_av1.last_err = noErr;

    VTDecompressionOutputCallbackRecord cb;
    cb.decompressionOutputCallback = apple_vt_av1_cb;
    cb.decompressionOutputRefCon = ctx;

    VTDecompressionSessionRef session = NULL;
    st_err = VTDecompressionSessionCreate(kCFAllocatorDefault, fmt_desc, spec, dest, &cb, &session);
    if (spec) CFRelease(spec);
    CFRelease(dest);
    if (st_err != noErr || !session) {
        if (session) CFRelease(session);
        CFRelease(fmt_desc);
        pthread_mutex_destroy(&ctx->vt_av1.lock);
        ctx->vt_av1.lock_init = 0;
        return -1;
    }

    // Hint real-time playback pacing so Apple's media engine runs at low playback DVFS clocks.
    VTSessionSetProperty(session, kVTDecompressionPropertyKey_RealTime, kCFBooleanTrue);

    ctx->vt_av1.session = session;
    ctx->vt_av1.fmt_desc = fmt_desc;
    ctx->vt_av1.bpc = bpc;
    ctx->vt_av1.active = 1;
    return 0;
}

static int apple_vt_av1_send(HoloFf* ctx, AVPacket* pkt) {
    if (!ctx || !ctx->vt_av1.active || !ctx->vt_av1.session || !pkt || !pkt->data || pkt->size <= 0) {
        return 0;
    }
    CMBlockBufferRef block = NULL;
    OSStatus st = CMBlockBufferCreateWithMemoryBlock(
        kCFAllocatorDefault, NULL, (size_t)pkt->size, kCFAllocatorDefault,
        NULL, 0, (size_t)pkt->size, kCMBlockBufferAssureMemoryNowFlag, &block);
    if (st != noErr || !block) {
        if (block) CFRelease(block);
        return -1;
    }
    st = CMBlockBufferReplaceDataBytes(pkt->data, block, 0, (size_t)pkt->size);
    if (st != noErr) {
        CFRelease(block);
        return -1;
    }

    AVStream* vst = ctx->fmt->streams[ctx->video_idx];
    int64_t raw_pts = (pkt->pts != AV_NOPTS_VALUE) ? pkt->pts : pkt->dts;
    CMSampleTimingInfo timing;
    timing.duration = kCMTimeInvalid;
    timing.decodeTimeStamp = kCMTimeInvalid;
    if (raw_pts != AV_NOPTS_VALUE) {
        int64_t us = av_rescale_q(raw_pts, vst->time_base, (AVRational){1, 1000000});
        timing.presentationTimeStamp = CMTimeMake(us, 1000000);
    } else {
        timing.presentationTimeStamp = kCMTimeInvalid;
    }

    size_t sample_size = (size_t)pkt->size;
    CMSampleBufferRef sbuf = NULL;
    st = CMSampleBufferCreateReady(
        kCFAllocatorDefault, block, ctx->vt_av1.fmt_desc,
        1, 1, &timing, 1, &sample_size, &sbuf);
    CFRelease(block);
    if (st != noErr || !sbuf) {
        if (sbuf) CFRelease(sbuf);
        return -1;
    }

    VTDecodeInfoFlags info_flags = 0;
    // Synchronous decode (flags = 0) guarantees the callback runs before returning and keeps
    // memory bounded to 1 active decode slot while the AV1 ASIC runs at playback clocks.
    st = VTDecompressionSessionDecodeFrame(
        ctx->vt_av1.session, sbuf, 0, (void*)(intptr_t)raw_pts, &info_flags);
    CFRelease(sbuf);
    if (st != noErr) {
        return -1;
    }
    pthread_mutex_lock(&ctx->vt_av1.lock);
    OSStatus cb_err = ctx->vt_av1.last_err;
    ctx->vt_av1.last_err = noErr;
    pthread_mutex_unlock(&ctx->vt_av1.lock);
    return (cb_err == noErr) ? 0 : -1;
}

static int apple_vt_av1_pop(HoloFf* ctx, CVPixelBufferRef* out_cv, int64_t* out_pts) {
    if (!ctx || !ctx->vt_av1.active || !ctx->vt_av1.lock_init) return 0;
    AppleVtAv1* v = &ctx->vt_av1;
    pthread_mutex_lock(&v->lock);
    if (v->q_len <= 0) {
        pthread_mutex_unlock(&v->lock);
        return 0;
    }
    *out_cv = v->q[v->q_head].cv;
    *out_pts = v->q[v->q_head].pts;
    v->q[v->q_head].cv = NULL;
    v->q_head = (v->q_head + 1) % VT_AV1_Q_CAP;
    v->q_len--;
    pthread_mutex_unlock(&v->lock);
    return 1;
}

static int apple_copy_cv_to_avframe(CVPixelBufferRef cv, AVFrame* dst) {
    if (!cv || !dst) return -1;
    OSType pix = CVPixelBufferGetPixelFormatType(cv);
    enum AVPixelFormat avfmt = AV_PIX_FMT_NONE;
    int bpp = 1;
    if (pix == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
        pix == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange) {
        avfmt = AV_PIX_FMT_NV12;
        bpp = 1;
    } else if (pix == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
               pix == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange) {
        avfmt = AV_PIX_FMT_P010LE;
        bpp = 2;
    } else {
        return -1;
    }
    if (CVPixelBufferLockBaseAddress(cv, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) {
        return -1;
    }
    int w = (int)CVPixelBufferGetWidth(cv);
    int h = (int)CVPixelBufferGetHeight(cv);
    av_frame_unref(dst);
    dst->format = avfmt;
    dst->width = w;
    dst->height = h;
    if (av_frame_get_buffer(dst, 32) < 0) {
        CVPixelBufferUnlockBaseAddress(cv, kCVPixelBufferLock_ReadOnly);
        return -1;
    }
    const uint8_t* y_src = (const uint8_t*)CVPixelBufferGetBaseAddressOfPlane(cv, 0);
    size_t y_stride = CVPixelBufferGetBytesPerRowOfPlane(cv, 0);
    const uint8_t* uv_src = (const uint8_t*)CVPixelBufferGetBaseAddressOfPlane(cv, 1);
    size_t uv_stride = CVPixelBufferGetBytesPerRowOfPlane(cv, 1);
    if (!y_src || !uv_src) {
        CVPixelBufferUnlockBaseAddress(cv, kCVPixelBufferLock_ReadOnly);
        return -1;
    }
    int y_row_bytes = w * bpp;
    for (int r = 0; r < h; r++) {
        memcpy(dst->data[0] + (size_t)r * (size_t)dst->linesize[0],
               y_src + (size_t)r * y_stride, (size_t)y_row_bytes);
    }
    int uv_h = (h + 1) / 2;
    int uv_row_bytes = ((w + 1) / 2) * 2 * bpp;
    for (int r = 0; r < uv_h; r++) {
        memcpy(dst->data[1] + (size_t)r * (size_t)dst->linesize[1],
               uv_src + (size_t)r * uv_stride, (size_t)uv_row_bytes);
    }
    CVPixelBufferUnlockBaseAddress(cv, kCVPixelBufferLock_ReadOnly);
    return 0;
}
#endif

static void apply_audio_discard(HoloFf* ctx) {
    for (int i = 0; i < ctx->num_audio; i++) {
        int idx = ctx->audio_tracks[i].stream_idx;
        if (idx >= 0 && (unsigned)idx < ctx->fmt->nb_streams) {
            ctx->fmt->streams[idx]->discard =
                (ctx->audio_tracks[i].id == ctx->selected_audio_id) ? AVDISCARD_DEFAULT : AVDISCARD_ALL;
        }
    }
}

static int64_t ts_to_ms(int64_t ts, AVRational tb) {
    if (ts == AV_NOPTS_VALUE) return 0;
    return av_rescale_q(ts, tb, (AVRational){1, 1000});
}

static int64_t ts_to_ms_norm(HoloFf* ctx, int64_t ts, AVRational tb, int64_t fallback_ms) {
    if (ts == AV_NOPTS_VALUE) return fallback_ms;
    int64_t us = av_rescale_q(ts, tb, (AVRational){1, AV_TIME_BASE});
    if (ctx && ctx->start_time_us != AV_NOPTS_VALUE && ctx->start_time_us != 0) {
        us -= ctx->start_time_us;
    }
    int64_t ms = us / 1000;
    return ms < 0 ? 0 : ms;
}

static int64_t target_ms_to_av_ts(HoloFf* ctx, int64_t target_ms) {
    if (target_ms < 0) target_ms = 0;
    int64_t ts = target_ms * (AV_TIME_BASE / 1000);
    if (ctx && ctx->start_time_us != AV_NOPTS_VALUE && ctx->start_time_us != 0) {
        ts += ctx->start_time_us;
    }
    return ts;
}

static int ci_starts_with(const char* s, const char* pfx) {
    if (!s || !pfx) return 0;
    while (*pfx) {
        if (tolower((unsigned char)*s) != tolower((unsigned char)*pfx)) return 0;
        s++;
        pfx++;
    }
    return 1;
}

static int is_http_url(const char* url) {
    if (!url) return 0;
    return ci_starts_with(url, "http://") || ci_starts_with(url, "https://") ||
           ci_starts_with(url, "hls+http://") || ci_starts_with(url, "hls+https://");
}

static int classify_color_space(enum AVColorSpace cs, int w, int h) {
    switch (cs) {
        case AVCOL_SPC_BT2020_NCL:
        case AVCOL_SPC_BT2020_CL:
            return HOLO_FF_CS_BT2020;
        case AVCOL_SPC_SMPTE170M:
        case AVCOL_SPC_BT470BG:
        case AVCOL_SPC_FCC:
            return HOLO_FF_CS_BT601;
        case AVCOL_SPC_BT709:
        case AVCOL_SPC_SMPTE240M:
            return HOLO_FF_CS_BT709;
        default:
            return (w >= 1280 || h >= 720) ? HOLO_FF_CS_BT709 : HOLO_FF_CS_BT601;
    }
}

static int classify_color_trc(enum AVColorTransferCharacteristic trc) {
    if (trc == AVCOL_TRC_SMPTE2084) return HOLO_FF_TRC_PQ;
    if (trc == AVCOL_TRC_ARIB_STD_B67) return HOLO_FF_TRC_HLG;
    return HOLO_FF_TRC_SDR;
}

static int effective_color_trc(const AVFrame* f, const AVStream* st) {
    if (f && f->color_trc != AVCOL_TRC_UNSPECIFIED) {
        return classify_color_trc(f->color_trc);
    }
    if (st && st->codecpar && st->codecpar->color_trc != AVCOL_TRC_UNSPECIFIED) {
        return classify_color_trc(st->codecpar->color_trc);
    }
    return HOLO_FF_TRC_SDR;
}

static int is_bitmap_sub_codec(enum AVCodecID id) {
    return id == AV_CODEC_ID_HDMV_PGS_SUBTITLE ||
           id == AV_CODEC_ID_DVD_SUBTITLE ||
           id == AV_CODEC_ID_DVB_SUBTITLE ||
           id == AV_CODEC_ID_XSUB;
}

static const char* DEFAULT_BROWSER_UA =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

static void build_open_opts(AVDictionary** opts, const char* url,
                            const char* user_agent, const char* referer,
                            const char* headers_crlf) {
    int http = is_http_url(url);
    int hls_like = http || ci_contains(url, ".m3u8") || ci_contains(url, ".m3u");
    if (hls_like) {
        av_dict_set(opts, "allowed_extensions", "ALL", 0);
        av_dict_set(opts, "extension_picky", "0", 0);
        av_dict_set(opts, "seg_max_retry", "3", 0);
        av_dict_set(opts, "protocol_whitelist", "file,crypto,data,http,https,tcp,tls,pipe,subfile,async,hls", 0);
    }
    if (http) {
        av_dict_set(opts, "reconnect", "1", 0);
        av_dict_set(opts, "reconnect_streamed", "1", 0);
        av_dict_set(opts, "reconnect_on_network_error", "1", 0);
        av_dict_set(opts, "reconnect_delay_max", "5", 0);
        av_dict_set(opts, "rw_timeout", "15000000", 0);
        av_dict_set(opts, "timeout", "15000000", 0);
        av_dict_set(opts, "http_multiple", "0", 0);
        av_dict_set(opts, "http_persistent", "1", 0);
        const char* ua = (user_agent && *user_agent) ? user_agent : DEFAULT_BROWSER_UA;
        av_dict_set(opts, "user_agent", ua, 0);
        if (referer && *referer) {
            av_dict_set(opts, "referer", referer, 0);
        }
        if (headers_crlf && *headers_crlf) {
            size_t hl = strlen(headers_crlf);
            if (hl >= 2 && headers_crlf[hl - 2] == '\r' && headers_crlf[hl - 1] == '\n') {
                av_dict_set(opts, "headers", headers_crlf, 0);
            } else {
                char* hbuf = (char*)malloc(hl + 3);
                if (hbuf) {
                    memcpy(hbuf, headers_crlf, hl);
                    hbuf[hl] = '\r';
                    hbuf[hl + 1] = '\n';
                    hbuf[hl + 2] = '\0';
                    av_dict_set(opts, "headers", hbuf, 0);
                    free(hbuf);
                }
            }
        }
    }
}

#ifdef _WIN32
static void pkt_q_flush_locked(HoloFf* ctx) {
    while (ctx->pkt_q_len > 0) {
        AVPacket* p = ctx->pkt_q[ctx->pkt_q_head];
        ctx->pkt_q[ctx->pkt_q_head] = NULL;
        ctx->pkt_q_head = (ctx->pkt_q_head + 1) % PKT_Q_CAP;
        ctx->pkt_q_len--;
        if (p) {
            av_packet_free(&p);
        }
    }
    ctx->pkt_q_head = 0;
    ctx->pkt_q_tail = 0;
    ctx->pkt_q_bytes = 0;
}

static DWORD WINAPI ff_pkt_reader_proc(LPVOID arg) {
    HoloFf* ctx = (HoloFf*)arg;
    AVPacket* rp = av_packet_alloc();
    if (!rp) {
        EnterCriticalSection(&ctx->pkt_q_cs);
        ctx->reader_err = AVERROR(ENOMEM);
        set_err(ctx->reader_err_msg, sizeof(ctx->reader_err_msg), "out of memory");
        WakeAllConditionVariable(&ctx->pkt_q_not_empty);
        LeaveCriticalSection(&ctx->pkt_q_cs);
        return 0;
    }

    for (;;) {
        EnterCriticalSection(&ctx->pkt_q_cs);
        for (;;) {
            if (ctx->reader_stop || InterlockedCompareExchange(&ctx->aborted, 0, 0) != 0) {
                LeaveCriticalSection(&ctx->pkt_q_cs);
                av_packet_free(&rp);
                return 0;
            }
            if (ctx->seek_req) {
                int64_t target_ms = ctx->seek_target_ms;
                pkt_q_flush_locked(ctx);
                ctx->reader_eof = 0;
                ctx->reader_err = 0;
                ctx->reader_err_msg[0] = '\0';
                LeaveCriticalSection(&ctx->pkt_q_cs);

                clear_last_ff_err();
                int64_t ts = target_ms_to_av_ts(ctx, target_ms);
                int sr = av_seek_frame(ctx->fmt, -1, ts, AVSEEK_FLAG_BACKWARD);
                if (sr < 0) {
                    sr = av_seek_frame(ctx->fmt, -1, ts, 0);
                }

                EnterCriticalSection(&ctx->pkt_q_cs);
                ctx->seek_rc = sr;
                ctx->seek_req = 0;
                ctx->seek_done_gen = ctx->seek_req_gen;
                WakeAllConditionVariable(&ctx->pkt_q_cmd_done);
                continue;
            }
            if (ctx->audio_discard_req) {
                LeaveCriticalSection(&ctx->pkt_q_cs);
                apply_audio_discard(ctx);
                EnterCriticalSection(&ctx->pkt_q_cs);
                ctx->audio_discard_req = 0;
                ctx->audio_done_gen = ctx->audio_req_gen;
                WakeAllConditionVariable(&ctx->pkt_q_cmd_done);
                continue;
            }
            if (ctx->reader_eof || ctx->reader_err < 0 ||
                ctx->pkt_q_len >= PKT_Q_CAP || ctx->pkt_q_bytes >= PKT_Q_MAX_BYTES) {
                SleepConditionVariableCS(&ctx->pkt_q_not_full, &ctx->pkt_q_cs, INFINITE);
                continue;
            }
            break;
        }
        LeaveCriticalSection(&ctx->pkt_q_cs);

        clear_last_ff_err();
        int r = av_read_frame(ctx->fmt, rp);
        if (r == AVERROR_EOF) {
            EnterCriticalSection(&ctx->pkt_q_cs);
            ctx->reader_eof = 1;
            WakeAllConditionVariable(&ctx->pkt_q_not_empty);
            LeaveCriticalSection(&ctx->pkt_q_cs);
            continue;
        } else if (r < 0) {
            EnterCriticalSection(&ctx->pkt_q_cs);
            ctx->reader_err = r;
            set_av_err(ctx->reader_err_msg, sizeof(ctx->reader_err_msg), "read error", r);
            WakeAllConditionVariable(&ctx->pkt_q_not_empty);
            LeaveCriticalSection(&ctx->pkt_q_cs);
            continue;
        }

        AVPacket* qp = av_packet_alloc();
        if (!qp) {
            av_packet_unref(rp);
            EnterCriticalSection(&ctx->pkt_q_cs);
            ctx->reader_err = AVERROR(ENOMEM);
            set_err(ctx->reader_err_msg, sizeof(ctx->reader_err_msg), "out of memory");
            WakeAllConditionVariable(&ctx->pkt_q_not_empty);
            LeaveCriticalSection(&ctx->pkt_q_cs);
            continue;
        }
        av_packet_move_ref(qp, rp);

        EnterCriticalSection(&ctx->pkt_q_cs);
        if (ctx->seek_req || ctx->reader_stop || InterlockedCompareExchange(&ctx->aborted, 0, 0) != 0) {
            av_packet_free(&qp);
        } else {
            size_t sz = (qp->size > 0) ? (size_t)qp->size : 0;
            ctx->pkt_q[ctx->pkt_q_tail] = qp;
            ctx->pkt_q_tail = (ctx->pkt_q_tail + 1) % PKT_Q_CAP;
            ctx->pkt_q_len++;
            ctx->pkt_q_bytes += sz;
            WakeAllConditionVariable(&ctx->pkt_q_not_empty);
        }
        LeaveCriticalSection(&ctx->pkt_q_cs);
    }
}

static int read_next_packet_from_queue(HoloFf* ctx, AVPacket* dst, char* err, int err_len) {
    EnterCriticalSection(&ctx->pkt_q_cs);
    while (ctx->pkt_q_len == 0 && !ctx->reader_eof && ctx->reader_err == 0 &&
           !ctx->reader_stop && InterlockedCompareExchange(&ctx->aborted, 0, 0) == 0) {
        SleepConditionVariableCS(&ctx->pkt_q_not_empty, &ctx->pkt_q_cs, INFINITE);
    }
    if (ctx->reader_stop || InterlockedCompareExchange(&ctx->aborted, 0, 0) != 0) {
        LeaveCriticalSection(&ctx->pkt_q_cs);
        set_err(err, err_len, "aborted");
        return -2;
    }
    if (ctx->pkt_q_len > 0) {
        AVPacket* qp = ctx->pkt_q[ctx->pkt_q_head];
        ctx->pkt_q[ctx->pkt_q_head] = NULL;
        ctx->pkt_q_head = (ctx->pkt_q_head + 1) % PKT_Q_CAP;
        ctx->pkt_q_len--;
        size_t sz = (qp && qp->size > 0) ? (size_t)qp->size : 0;
        ctx->pkt_q_bytes = (ctx->pkt_q_bytes >= sz) ? (ctx->pkt_q_bytes - sz) : 0;
        av_packet_move_ref(dst, qp);
        av_packet_free(&qp);
        WakeAllConditionVariable(&ctx->pkt_q_not_full);
        LeaveCriticalSection(&ctx->pkt_q_cs);
        return 0;
    }
    if (ctx->reader_eof) {
        LeaveCriticalSection(&ctx->pkt_q_cs);
        return AVERROR_EOF;
    }
    int r = (ctx->reader_err < 0) ? ctx->reader_err : AVERROR(EIO);
    if (err && err_len > 0) {
        if (ctx->reader_err_msg[0] != '\0') {
            snprintf(err, (size_t)err_len, "%s", ctx->reader_err_msg);
        } else {
            set_av_err(err, err_len, "read error", r);
        }
    }
    LeaveCriticalSection(&ctx->pkt_q_cs);
    return -3;
}
#endif

HoloFf* holo_ff_open(const char* url, const char* headers_crlf, const char* user_agent,
                     const char* referer, int64_t start_ms, int audio_only,
                     char* err, int err_len) {
    return holo_ff_open_with_surface(url, headers_crlf, user_agent, referer, start_ms, audio_only, NULL, err, err_len);
}

HoloFf* holo_ff_open_with_surface(const char* url, const char* headers_crlf, const char* user_agent,
                                  const char* referer, int64_t start_ms, int audio_only,
                                  void* android_surface, char* err, int err_len) {
    if (!url || !*url) {
        set_err(err, err_len, "empty url");
        return NULL;
    }

    ensure_av_log_cb();
    clear_last_ff_err();
    avformat_network_init();

    HoloFf* ctx = (HoloFf*)calloc(1, sizeof(HoloFf));
    if (!ctx) {
        set_err(err, err_len, "out of memory");
        return NULL;
    }
#ifdef __ANDROID__
    if (android_surface && !audio_only) {
        ctx->android_surface = android_new_global_ref(android_surface);
    }
#else
    (void)android_surface;
#endif
    ctx->audio_only = audio_only ? 1 : 0;
    ctx->video_idx = -1;
    ctx->selected_audio_idx = -1;
    ctx->start_ms = start_ms > 0 ? start_ms : 0;
    ctx->start_time_us = AV_NOPTS_VALUE;
    ctx->last_vpts_ms = ctx->start_ms;
    ctx->last_apts_ms = ctx->start_ms;
    ctx->frame_dur_ms = 42;

    ctx->pkt = av_packet_alloc();
    ctx->pending_pkt = av_packet_alloc();
    ctx->vframe = av_frame_alloc();
    ctx->hw_sw_frame = av_frame_alloc();
    ctx->sw_frame = av_frame_alloc();
    ctx->aframe = av_frame_alloc();
    if (!ctx->pkt || !ctx->pending_pkt || !ctx->vframe || !ctx->hw_sw_frame || !ctx->sw_frame || !ctx->aframe) {
        set_err(err, err_len, "frame/packet alloc failed");
        holo_ff_close(ctx);
        return NULL;
    }

    ctx->fmt = avformat_alloc_context();
    if (!ctx->fmt) {
        set_err(err, err_len, "avformat_alloc_context failed");
        holo_ff_close(ctx);
        return NULL;
    }
    ctx->fmt->interrupt_callback.callback = interrupt_cb;
    ctx->fmt->interrupt_callback.opaque = ctx;

    AVDictionary* opts = NULL;
    build_open_opts(&opts, url, user_agent, referer, headers_crlf);

    int r = avformat_open_input(&ctx->fmt, url, NULL, &opts);
    av_dict_free(&opts);
    if (r == AVERROR_INVALIDDATA && is_http_url(url)) {
        const AVInputFormat* hls_fmt = av_find_input_format("hls");
        if (hls_fmt) {
            if (ctx->fmt) {
                avformat_close_input(&ctx->fmt);
            }
            ctx->fmt = avformat_alloc_context();
            if (ctx->fmt) {
                ctx->fmt->interrupt_callback.callback = interrupt_cb;
                ctx->fmt->interrupt_callback.opaque = ctx;
                AVDictionary* hls_opts = NULL;
                build_open_opts(&hls_opts, url, user_agent, referer, headers_crlf);
                clear_last_ff_err();
                r = avformat_open_input(&ctx->fmt, url, hls_fmt, &hls_opts);
                av_dict_free(&hls_opts);
            }
        }
    }
    if (r < 0) {
        set_av_err(err, err_len, "open failed", r);
        holo_ff_close(ctx);
        return NULL;
    }

    int http_open = is_http_url(url);
    if (http_open) {
        ctx->fmt->probesize = ctx->audio_only ? (128 * 1024) : (512 * 1024);
        ctx->fmt->max_analyze_duration = ctx->audio_only ? 500000 : 1500000;
    }

    r = avformat_find_stream_info(ctx->fmt, NULL);
    if (r < 0) {
        set_av_err(err, err_len, "stream info failed", r);
        holo_ff_close(ctx);
        return NULL;
    }
    if (ctx->fmt->start_time != AV_NOPTS_VALUE && ctx->fmt->start_time > 0) {
        ctx->start_time_us = ctx->fmt->start_time;
    }

    if (!ctx->audio_only) {
        int best_v = av_find_best_stream(ctx->fmt, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
        if (best_v >= 0 && (ctx->fmt->streams[best_v]->disposition & AV_DISPOSITION_ATTACHED_PIC)) {
            best_v = -1;
            for (unsigned i = 0; i < ctx->fmt->nb_streams; i++) {
                AVStream* cand = ctx->fmt->streams[i];
                if (cand->codecpar->codec_type == AVMEDIA_TYPE_VIDEO &&
                    !(cand->disposition & AV_DISPOSITION_ATTACHED_PIC)) {
                    best_v = (int)i;
                    break;
                }
            }
        }
        if (best_v >= 0) {
            AVStream* vst = ctx->fmt->streams[best_v];
            if (!(vst->disposition & AV_DISPOSITION_ATTACHED_PIC)) {
                ctx->video_idx = best_v;
                AVRational fr = av_guess_frame_rate(ctx->fmt, vst, NULL);
                if (fr.num > 0 && fr.den > 0) {
                    double f = av_q2d(fr);
                    if (f > 1.0 && f < 240.0) ctx->frame_dur_ms = (int64_t)(1000.0 / f + 0.5);
                }
                const char* cname = avcodec_get_name(vst->codecpar->codec_id);
                copy_str(ctx->video_codec, sizeof(ctx->video_codec), cname);

                int want_hw = 0;
                ctx->hw_pix_fmt = AV_PIX_FMT_NONE;
#ifdef _WIN32
                if (!hwdec_disabled()) {
                    if (av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_D3D11VA, NULL, NULL, 0) >= 0 &&
                        ctx->hw_device_ctx && d3d11_can_decode(ctx->hw_device_ctx, vst->codecpar)) {
                        ctx->hw_pix_fmt = AV_PIX_FMT_D3D11;
                        want_hw = 1;
                    }
                }
#elif defined(__APPLE__)
                if (!hwdec_disabled() && unix_codec_hw_candidate(vst->codecpar)) {
                    int apple_hw_ok = 1;
                    if (vst->codecpar->codec_id == AV_CODEC_ID_AV1) {
                        // 'av01' == kCMVideoCodecType_AV1 (M3+/A17 Pro+ only; false on M1/M2/A15).
                        apple_hw_ok = VTIsHardwareDecodeSupported(0x61763031u) ? 1 : 0;
                    }
#if TARGET_OS_IPHONE
                    if (vst->codecpar->codec_id == AV_CODEC_ID_VP9) {
                        // FFmpeg 7.1.1 gates supplemental VP9 VideoToolbox to !TARGET_OS_IPHONE;
                        // skip the doomed VT probe so VP9 opens straight into SW decode with zero seek-back.
                        apple_hw_ok = 0;
                    }
#endif
                    if (apple_hw_ok && vst->codecpar->codec_id == AV_CODEC_ID_AV1) {
                        // Direct VTDecompressionSession ('av01') bypasses FFmpeg 7.1.1's missing
                        // av1_videotoolbox hwaccel and exports IOSurface directly to Metal.
                        ctx->hw_pix_fmt = AV_PIX_FMT_VIDEOTOOLBOX;
                        want_hw = 1;
                    } else if (apple_hw_ok &&
                        av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_VIDEOTOOLBOX, NULL, NULL, 0) >= 0 &&
                        ctx->hw_device_ctx) {
                        ctx->hw_pix_fmt = AV_PIX_FMT_VIDEOTOOLBOX;
                        want_hw = 1;
                    }
                }
#elif defined(__ANDROID__)
                if (!hwdec_disabled() && unix_codec_hw_candidate(vst->codecpar) &&
                    android_mediacodec_name(vst->codecpar->codec_id) != NULL) {
                    want_hw = 1;
                }
#elif defined(__linux__) && !defined(__ANDROID__)
                if (!hwdec_disabled() && unix_codec_hw_candidate(vst->codecpar)) {
                    const char* pref = getenv("HOLO_LINUX_HWDEC");
                    int try_cuda = !pref || !*pref || strcmp(pref, "cuda") == 0 || strcmp(pref, "nvdec") == 0;
                    int try_vaapi = !pref || !*pref || strcmp(pref, "vaapi") == 0;
                    if (try_cuda &&
                        av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_CUDA, NULL, NULL, 0) >= 0 &&
                        ctx->hw_device_ctx) {
                        ctx->hw_pix_fmt = AV_PIX_FMT_CUDA;
                        want_hw = 1;
                    }
                    if (!want_hw && try_vaapi) {
                        const char* nodes[] = { "/dev/dri/renderD128", "/dev/dri/renderD129", NULL };
                        for (int ni = 0; ni < 3; ni++) {
                            if (av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_VAAPI, nodes[ni], NULL, 0) >= 0 &&
                                ctx->hw_device_ctx) {
                                ctx->hw_pix_fmt = AV_PIX_FMT_VAAPI;
                                want_hw = 1;
                                break;
                            }
                        }
                    }
                }
#endif
                if (vst->codecpar->codec_id == AV_CODEC_ID_AV1) {
#ifdef __APPLE__
                    if (want_hw && apple_vt_av1_open(ctx, vst) == 0) {
                        ctx->video_is_av1 = 0;
                        ctx->hwaccel_active = 1;
#if !TARGET_OS_IPHONE
                    } else if (avcodec_find_decoder_by_name("libdav1d") != NULL &&
                               open_video_decoder(ctx, best_v, 0, err, err_len) == 0) {
                        ctx->video_is_av1 = 0;
                        ctx->hwaccel_active = 0;
#endif
                    } else {
                        ctx->video_is_av1 = 1;
                        ctx->hwaccel_active = 0;
                    }
#else
                    if (want_hw && open_video_decoder(ctx, best_v, 1, err, err_len) == 0) {
                        ctx->video_is_av1 = 0;
                        ctx->hwaccel_active = 1;
                    } else if (avcodec_find_decoder_by_name("libdav1d") != NULL &&
                               open_video_decoder(ctx, best_v, 0, err, err_len) == 0) {
                        ctx->video_is_av1 = 0;
                        ctx->hwaccel_active = 0;
                    } else {
                        ctx->video_is_av1 = 1;
                        ctx->hwaccel_active = 0;
                    }
#endif
                } else if (want_hw && open_video_decoder(ctx, best_v, 1, err, err_len) == 0) {
                    ctx->hwaccel_active = 1;
                } else {
                    ctx->hwaccel_active = 0;
                    if (open_video_decoder(ctx, best_v, 0, err, err_len) < 0) {
                        holo_ff_close(ctx);
                        return NULL;
                    }
                }
            }
        }
    }

    int def_audio = -1;
    int first_sub = -1;
    int def_sub = -1;

    for (unsigned i = 0; i < ctx->fmt->nb_streams; i++) {
        AVStream* st = ctx->fmt->streams[i];
        AVDictionaryEntry* lang_e = av_dict_get(st->metadata, "language", NULL, 0);
        AVDictionaryEntry* title_e = av_dict_get(st->metadata, "title", NULL, 0);
        AVDictionaryEntry* fname_e = av_dict_get(st->metadata, "filename", NULL, 0);
        AVDictionaryEntry* mime_e = av_dict_get(st->metadata, "mimetype", NULL, 0);

        if (st->codecpar->codec_type == AVMEDIA_TYPE_AUDIO && ctx->num_audio < MAX_AUDIO_TRACKS) {
            TrackSlot* t = &ctx->audio_tracks[ctx->num_audio];
            t->stream_idx = (int32_t)i;
            t->id = ctx->num_audio + 1;
            t->is_default = (st->disposition & AV_DISPOSITION_DEFAULT) ? 1 : 0;
            copy_str(t->lang, sizeof(t->lang), lang_e ? lang_e->value : "");
            copy_str(t->title, sizeof(t->title), title_e ? title_e->value : "");
            copy_str(t->codec, sizeof(t->codec), avcodec_get_name(st->codecpar->codec_id));
            if (def_audio < 0 && t->is_default) def_audio = t->id;
            ctx->num_audio++;
        } else if (st->codecpar->codec_type == AVMEDIA_TYPE_SUBTITLE && ctx->num_sub < MAX_SUB_TRACKS) {
            TrackSlot* t = &ctx->sub_tracks[ctx->num_sub];
            t->stream_idx = (int32_t)i;
            t->id = ctx->num_sub + 1;
            t->is_default = (st->disposition & AV_DISPOSITION_DEFAULT) ? 1 : 0;
            t->is_ass = (st->codecpar->codec_id == AV_CODEC_ID_ASS || st->codecpar->codec_id == AV_CODEC_ID_SSA) ? 1 : 0;
            t->is_bitmap = is_bitmap_sub_codec(st->codecpar->codec_id) ? 1 : 0;
            t->sdec = NULL;
            copy_str(t->lang, sizeof(t->lang), lang_e ? lang_e->value : "");
            copy_str(t->title, sizeof(t->title), title_e ? title_e->value : "");
            copy_str(t->codec, sizeof(t->codec), avcodec_get_name(st->codecpar->codec_id));
            if (first_sub < 0) first_sub = t->id;
            if (def_sub < 0 && t->is_default) def_sub = t->id;
            ctx->num_sub++;
        } else if (st->codecpar->codec_type == AVMEDIA_TYPE_ATTACHMENT && ctx->num_attachments < MAX_ATTACHMENTS) {
            const char* fname = fname_e ? fname_e->value : "";
            const char* mime = mime_e ? mime_e->value : "";
            int is_font = ci_ends_with(fname, ".ttf") || ci_ends_with(fname, ".otf") || ci_ends_with(fname, ".ttc") ||
                          ci_contains(mime, "font") || ci_contains(mime, "truetype") || ci_contains(mime, "opentype");
            if (is_font && st->codecpar->extradata && st->codecpar->extradata_size > 0) {
                AttachSlot* a = &ctx->attachments[ctx->num_attachments++];
                copy_str(a->name, sizeof(a->name), *fname ? fname : "embedded.ttf");
                a->data = st->codecpar->extradata;
                a->len = st->codecpar->extradata_size;
            }
        } else if ((int)i != ctx->video_idx) {
            st->discard = AVDISCARD_ALL;
        }
    }

    if (ctx->num_audio > 0) {
        int pick = (def_audio > 0) ? def_audio : ctx->audio_tracks[0].id;
        char aerr[256];
        if (holo_ff_select_audio(ctx, pick) < 0) {
            set_err(aerr, sizeof(aerr), "audio open failed");
            // Keep going cleanly even if an obscure audio track fails to open
            ctx->selected_audio_id = 0;
            ctx->selected_audio_idx = -1;
        }
    }
    ctx->selected_sub_id = (def_sub > 0) ? def_sub : ((first_sub > 0) ? first_sub : 0);

    if (start_ms > 0) {
        holo_ff_seek(ctx, start_ms);
    }

#ifdef _WIN32
    if (http_open) {
        InitializeCriticalSection(&ctx->pkt_q_cs);
        InitializeConditionVariable(&ctx->pkt_q_not_empty);
        InitializeConditionVariable(&ctx->pkt_q_not_full);
        InitializeConditionVariable(&ctx->pkt_q_cmd_done);
        ctx->pkt_q_init = 1;
        ctx->use_reader_thread = 1;
        ctx->reader_thread = CreateThread(NULL, 0, ff_pkt_reader_proc, ctx, 0, NULL);
        if (!ctx->reader_thread) {
            ctx->use_reader_thread = 0;
            DeleteCriticalSection(&ctx->pkt_q_cs);
            ctx->pkt_q_init = 0;
        }
    }
#endif

    return ctx;
}

void holo_ff_abort(HoloFf* ctx) {
    if (!ctx) return;
#ifdef _WIN32
    InterlockedExchange(&ctx->aborted, 1);
    if (ctx->pkt_q_init) {
        EnterCriticalSection(&ctx->pkt_q_cs);
        WakeAllConditionVariable(&ctx->pkt_q_not_empty);
        WakeAllConditionVariable(&ctx->pkt_q_not_full);
        WakeAllConditionVariable(&ctx->pkt_q_cmd_done);
        LeaveCriticalSection(&ctx->pkt_q_cs);
    }
#else
    __atomic_store_n(&ctx->aborted, 1, __ATOMIC_SEQ_CST);
#endif
}

void holo_ff_close(HoloFf* ctx) {
    if (!ctx) return;
    holo_ff_abort(ctx);
#ifdef _WIN32
    if (ctx->pkt_q_init) {
        EnterCriticalSection(&ctx->pkt_q_cs);
        ctx->reader_stop = 1;
        WakeAllConditionVariable(&ctx->pkt_q_not_empty);
        WakeAllConditionVariable(&ctx->pkt_q_not_full);
        WakeAllConditionVariable(&ctx->pkt_q_cmd_done);
        LeaveCriticalSection(&ctx->pkt_q_cs);
        if (ctx->reader_thread) {
            WaitForSingleObject(ctx->reader_thread, INFINITE);
            CloseHandle(ctx->reader_thread);
            ctx->reader_thread = NULL;
        }
        EnterCriticalSection(&ctx->pkt_q_cs);
        pkt_q_flush_locked(ctx);
        LeaveCriticalSection(&ctx->pkt_q_cs);
        DeleteCriticalSection(&ctx->pkt_q_cs);
        ctx->pkt_q_init = 0;
        ctx->use_reader_thread = 0;
    }
#endif
    free_swr(ctx);
    vpkt_q_flush(ctx);
    if (ctx->sws) sws_freeContext(ctx->sws);
#ifdef __APPLE__
    apple_vt_av1_close(ctx);
#endif
    free_video_decoder(ctx);
#ifdef __ANDROID__
    android_delete_global_ref(&ctx->android_surface);
#endif
    if (ctx->hw_device_ctx) av_buffer_unref(&ctx->hw_device_ctx);
    if (ctx->adec) avcodec_free_context(&ctx->adec);
    if (ctx->pkt) av_packet_free(&ctx->pkt);
    if (ctx->pending_pkt) av_packet_free(&ctx->pending_pkt);
    if (ctx->vframe) av_frame_free(&ctx->vframe);
    if (ctx->hw_sw_frame) av_frame_free(&ctx->hw_sw_frame);
    if (ctx->sw_frame) av_frame_free(&ctx->sw_frame);
    if (ctx->aframe) av_frame_free(&ctx->aframe);
    for (int i = 0; i < ctx->num_sub; i++) {
        if (ctx->sub_tracks[i].sdec) avcodec_free_context(&ctx->sub_tracks[i].sdec);
    }
    if (ctx->fmt) avformat_close_input(&ctx->fmt);
    free(ctx->pcm_buf);
    free(ctx->pkt_buf);
    free(ctx->sub_rgba_buf);
    free(ctx);
}

int holo_ff_info(HoloFf* ctx, HoloFfInfo* out) {
    if (!ctx || !ctx->fmt || !out) return -1;
    memset(out, 0, sizeof(*out));
    if (ctx->fmt->duration != AV_NOPTS_VALUE && ctx->fmt->duration > 0) {
        out->dur_ms = ctx->fmt->duration / (AV_TIME_BASE / 1000);
    }
    if (ctx->video_idx >= 0) {
        AVStream* st = ctx->fmt->streams[ctx->video_idx];
        out->w = st->codecpar->width;
        out->h = st->codecpar->height;
        AVRational sar = av_guess_sample_aspect_ratio(ctx->fmt, st, NULL);
        if (sar.num > 0 && sar.den > 0) {
            out->sar_num = sar.num;
            out->sar_den = sar.den;
        } else {
            out->sar_num = 1;
            out->sar_den = 1;
        }
        const AVPacketSideData* sd = av_packet_side_data_get(
            st->codecpar->coded_side_data, st->codecpar->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
        if (sd && sd->size >= 9 * (int)sizeof(int32_t)) {
            double theta = av_display_rotation_get((const int32_t*)sd->data);
            if (!isnan(theta)) {
                int rot = ((int)llround(-theta)) % 360;
                if (rot < 0) rot += 360;
                // Snap to nearest 90 degrees
                rot = ((rot + 45) / 90 * 90) % 360;
                out->rotation_deg = rot;
            }
        }
        AVRational r = av_guess_frame_rate(ctx->fmt, st, NULL);
        if (r.num > 0 && r.den > 0) {
            out->fps = av_q2d(r);
        }
    }
    out->video_is_av1 = ctx->video_is_av1;
    out->num_audio = ctx->num_audio;
    out->num_sub = ctx->num_sub;
    out->num_attachments = ctx->num_attachments;
    out->selected_audio_id = ctx->selected_audio_id;
    out->selected_sub_id = ctx->selected_sub_id;
    out->hwaccel = ctx->hwaccel_active;
    copy_str(out->video_codec, sizeof(out->video_codec), ctx->video_codec);
    return 0;
}

int holo_ff_track(HoloFf* ctx, int kind, int idx, HoloFfTrack* out) {
    if (!ctx || !ctx->fmt || !out) return -1;
    TrackSlot* list = NULL;
    int count = 0;
    if (kind == HOLO_FF_TRACK_AUDIO) {
        list = ctx->audio_tracks;
        count = ctx->num_audio;
    } else if (kind == HOLO_FF_TRACK_SUB) {
        list = ctx->sub_tracks;
        count = ctx->num_sub;
    } else {
        return -1;
    }
    if (idx < 0 || idx >= count) return -1;
    TrackSlot* t = &list[idx];
    AVStream* st = ctx->fmt->streams[t->stream_idx];
    memset(out, 0, sizeof(*out));
    out->id = t->id;
    out->is_default = t->is_default;
    out->is_ass = t->is_ass;
    out->is_bitmap = t->is_bitmap;
    out->extradata = st->codecpar->extradata;
    out->extradata_len = st->codecpar->extradata ? st->codecpar->extradata_size : 0;
    copy_str(out->lang, sizeof(out->lang), t->lang);
    copy_str(out->title, sizeof(out->title), t->title);
    copy_str(out->codec, sizeof(out->codec), t->codec);
    return 0;
}

int holo_ff_attachment(HoloFf* ctx, int idx, const char** name, const uint8_t** data, int* len) {
    if (!ctx || idx < 0 || idx >= ctx->num_attachments) return -1;
    if (name) *name = ctx->attachments[idx].name;
    if (data) *data = ctx->attachments[idx].data;
    if (len) *len = ctx->attachments[idx].len;
    return 0;
}

static void request_audio_discard(HoloFf* ctx) {
#ifdef _WIN32
    if (ctx->use_reader_thread && ctx->pkt_q_init) {
        EnterCriticalSection(&ctx->pkt_q_cs);
        uint32_t gen = ++ctx->audio_req_gen;
        ctx->audio_discard_req = 1;
        WakeAllConditionVariable(&ctx->pkt_q_not_full);
        while (ctx->audio_done_gen != gen && !ctx->reader_stop &&
               InterlockedCompareExchange(&ctx->aborted, 0, 0) == 0) {
            SleepConditionVariableCS(&ctx->pkt_q_cmd_done, &ctx->pkt_q_cs, INFINITE);
        }
        LeaveCriticalSection(&ctx->pkt_q_cs);
        return;
    }
#endif
    apply_audio_discard(ctx);
}

int holo_ff_select_audio(HoloFf* ctx, int audio_id) {
    if (!ctx || !ctx->fmt) return -1;
    if (ctx->adec) avcodec_free_context(&ctx->adec);
    free_swr(ctx);
    ctx->selected_audio_id = 0;
    ctx->selected_audio_idx = -1;
    if (audio_id <= 0) {
        request_audio_discard(ctx);
        return 0;
    }
    for (int i = 0; i < ctx->num_audio; i++) {
        if (ctx->audio_tracks[i].id == audio_id) {
            char err[320];
            if (open_decoder_for_stream(ctx->fmt, ctx->audio_tracks[i].stream_idx, &ctx->adec, err, sizeof(err)) < 0) {
                request_audio_discard(ctx);
                return -1;
            }
            ctx->selected_audio_id = audio_id;
            ctx->selected_audio_idx = ctx->audio_tracks[i].stream_idx;
            request_audio_discard(ctx);
            return 0;
        }
    }
    request_audio_discard(ctx);
    return -1;
}

int holo_ff_select_sub(HoloFf* ctx, int sub_id) {
    if (!ctx) return -1;
    if (sub_id <= 0) {
        ctx->selected_sub_id = 0;
        return 0;
    }
    for (int i = 0; i < ctx->num_sub; i++) {
        if (ctx->sub_tracks[i].id == sub_id) {
            ctx->selected_sub_id = sub_id;
            return 0;
        }
    }
    return -1;
}

int holo_ff_seek(HoloFf* ctx, int64_t target_ms) {
    if (!ctx || !ctx->fmt) return -1;
    clear_last_ff_err();
    if (target_ms < 0) target_ms = 0;
    int r = 0;
#ifdef _WIN32
    if (ctx->use_reader_thread && ctx->pkt_q_init) {
        EnterCriticalSection(&ctx->pkt_q_cs);
        pkt_q_flush_locked(ctx);
        uint32_t gen = ++ctx->seek_req_gen;
        ctx->seek_target_ms = target_ms;
        ctx->seek_req = 1;
        WakeAllConditionVariable(&ctx->pkt_q_not_full);
        while (ctx->seek_done_gen != gen && !ctx->reader_stop &&
               InterlockedCompareExchange(&ctx->aborted, 0, 0) == 0) {
            SleepConditionVariableCS(&ctx->pkt_q_cmd_done, &ctx->pkt_q_cs, INFINITE);
        }
        r = (InterlockedCompareExchange(&ctx->aborted, 0, 0) != 0 || ctx->reader_stop) ? -1 : ctx->seek_rc;
        LeaveCriticalSection(&ctx->pkt_q_cs);
    } else
#endif
    {
        int64_t ts = target_ms_to_av_ts(ctx, target_ms);
        r = av_seek_frame(ctx->fmt, -1, ts, AVSEEK_FLAG_BACKWARD);
        if (r < 0) {
            r = av_seek_frame(ctx->fmt, -1, ts, 0);
        }
    }
    if (r < 0) return -1;
    av_packet_unref(ctx->pkt);
    av_packet_unref(ctx->pending_pkt);
    vpkt_q_flush(ctx);
    av_frame_unref(ctx->vframe);
    av_frame_unref(ctx->hw_sw_frame);
    av_frame_unref(ctx->sw_frame);
    av_frame_unref(ctx->aframe);
    ctx->has_buffered_av_pkt = 0;
    ctx->vdec_poll_skip = 0;
#ifdef __APPLE__
    apple_vt_av1_flush(ctx);
#endif
    if (ctx->vdec) avcodec_flush_buffers(ctx->vdec);
    if (ctx->adec) avcodec_flush_buffers(ctx->adec);
    for (int i = 0; i < ctx->num_sub; i++) {
        if (ctx->sub_tracks[i].sdec) avcodec_flush_buffers(ctx->sub_tracks[i].sdec);
    }
    free_swr(ctx);
    ctx->last_vpts_ms = target_ms;
    ctx->last_apts_ms = target_ms;
    ctx->flushing_v = 0;
    ctx->flushing_a = 0;
    ctx->eof_input = 0;
    return 0;
}

static int ensure_sw_frame(HoloFf* ctx, AVFrame* src, AVFrame** out_frame) {
    int is_hw_fmt = 0;
#ifdef _WIN32
    if (src->format == AV_PIX_FMT_D3D11) is_hw_fmt = 1;
#elif defined(__APPLE__)
    if (src->format == AV_PIX_FMT_VIDEOTOOLBOX) is_hw_fmt = 1;
#elif defined(__linux__) && !defined(__ANDROID__)
    if (src->format == AV_PIX_FMT_CUDA || src->format == AV_PIX_FMT_VAAPI) is_hw_fmt = 1;
#endif
    if (is_hw_fmt) {
        av_frame_unref(ctx->hw_sw_frame);
        if (av_hwframe_transfer_data(ctx->hw_sw_frame, src, 0) < 0) return -1;
        ctx->hw_sw_frame->pts = src->pts;
        ctx->hw_sw_frame->best_effort_timestamp = src->best_effort_timestamp;
        ctx->hw_sw_frame->colorspace = src->colorspace;
        ctx->hw_sw_frame->color_range = src->color_range;
        ctx->hw_sw_frame->color_trc = src->color_trc;
        src = ctx->hw_sw_frame;
    }
    int src_fmt = src->format;
    if ((src_fmt == AV_PIX_FMT_YUV420P || src_fmt == AV_PIX_FMT_YUVJ420P || src_fmt == AV_PIX_FMT_YUV420P10LE) &&
        src->linesize[0] > 0 && src->linesize[1] > 0 && src->linesize[2] > 0) {
        *out_frame = src;
        return 0;
    }
    if ((src_fmt == AV_PIX_FMT_NV12 && src->linesize[0] > 0 && src->linesize[1] > 0 && (src->linesize[1] & 1) == 0) ||
        (src_fmt == AV_PIX_FMT_P010LE && src->linesize[0] > 0 && src->linesize[1] > 0 &&
         (src->linesize[0] & 1) == 0 && (src->linesize[1] & 3) == 0)) {
        *out_frame = src;
        return 0;
    }
    const AVPixFmtDescriptor* desc = av_pix_fmt_desc_get((enum AVPixelFormat)src_fmt);
    int is_hi = desc && desc->comp[0].depth > 8;
    int dst_fmt = is_hi ? AV_PIX_FMT_YUV420P10LE : AV_PIX_FMT_YUV420P;

    if (!ctx->sws || ctx->sws_w != src->width || ctx->sws_h != src->height ||
        ctx->sws_src_fmt != src_fmt || ctx->sws_dst_fmt != dst_fmt) {
        if (ctx->sws) sws_freeContext(ctx->sws);
        ctx->sws = sws_getContext(src->width, src->height, (enum AVPixelFormat)src_fmt,
                                  src->width, src->height, (enum AVPixelFormat)dst_fmt,
                                  SWS_BILINEAR, NULL, NULL, NULL);
        if (!ctx->sws) return -1;
        ctx->sws_w = src->width;
        ctx->sws_h = src->height;
        ctx->sws_src_fmt = src_fmt;
        ctx->sws_dst_fmt = dst_fmt;
        av_frame_unref(ctx->sw_frame);
        ctx->sw_frame->format = dst_fmt;
        ctx->sw_frame->width = src->width;
        ctx->sw_frame->height = src->height;
        if (av_frame_get_buffer(ctx->sw_frame, 32) < 0) return -1;
    }
    if (av_frame_make_writable(ctx->sw_frame) < 0) return -1;
    sws_scale(ctx->sws, (const uint8_t* const*)src->data, src->linesize, 0, src->height,
              ctx->sw_frame->data, ctx->sw_frame->linesize);
    ctx->sw_frame->pts = src->pts;
    ctx->sw_frame->best_effort_timestamp = src->best_effort_timestamp;
    ctx->sw_frame->colorspace = src->colorspace;
    ctx->sw_frame->color_range = src->color_range;
    ctx->sw_frame->color_trc = src->color_trc;
    *out_frame = ctx->sw_frame;
    return 0;
}

static void populate_yuv_event(AVFrame* f, int64_t pts_ms, HoloFfEvent* out) {
    memset(out, 0, sizeof(*out));
    out->kind = HOLO_FF_EVENT_VIDEO_YUV;
    out->pts_ms = pts_ms;
    out->w = f->width;
    out->h = f->height;
    out->uv_w = (f->width + 1) / 2;
    out->uv_h = (f->height + 1) / 2;
    int is_semi = (f->format == AV_PIX_FMT_NV12 || f->format == AV_PIX_FMT_P010LE);
    int is_10 = (f->format == AV_PIX_FMT_YUV420P10LE || f->format == AV_PIX_FMT_P010LE);
    out->bpc = is_10 ? 10 : 8;
    out->color_space = classify_color_space(f->colorspace, f->width, f->height);
    out->color_trc = classify_color_trc(f->color_trc);
    out->bt2020 = (out->color_space == HOLO_FF_CS_BT2020) ? 1 : 0;
    out->full_range = (f->color_range == AVCOL_RANGE_JPEG || f->format == AV_PIX_FMT_YUVJ420P) ? 1 : 0;
    out->pixel_fmt = is_semi ? HOLO_FF_PIX_SEMIPLANAR : HOLO_FF_PIX_PLANAR;
    out->y_stride_px = is_10 ? (f->linesize[0] / 2) : f->linesize[0];
    if (is_semi) {
        out->uv_stride_px = is_10 ? (f->linesize[1] / 4) : (f->linesize[1] / 2);
        out->y = f->data[0];
        out->u = f->data[1];
        out->v = NULL;
    } else {
        out->uv_stride_px = is_10 ? (f->linesize[1] / 2) : f->linesize[1];
        out->y = f->data[0];
        out->u = f->data[1];
        out->v = f->data[2];
    }
}

static void emit_video_frame(HoloFf* ctx, AVFrame* f, HoloFfEvent* out) {
    AVStream* st = ctx->fmt->streams[ctx->video_idx];
    int64_t pts = (f->best_effort_timestamp != AV_NOPTS_VALUE) ? f->best_effort_timestamp : f->pts;
    int64_t ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_vpts_ms + ctx->frame_dur_ms);
    ctx->last_vpts_ms = ms;
    populate_yuv_event(f, ms, out);
    if (out->color_trc == HOLO_FF_TRC_SDR) {
        out->color_trc = effective_color_trc(f, st);
    }
}

void holo_ff_set_d3d11_zero_copy(HoloFf* ctx, int enable) {
    if (!ctx) return;
#ifdef _WIN32
    InterlockedExchange(&ctx->d3d11_zero_copy, enable ? 1 : 0);
#else
    __atomic_store_n(&ctx->d3d11_zero_copy, enable ? 1 : 0, __ATOMIC_SEQ_CST);
#endif
}

void holo_ff_set_video_paused(HoloFf* ctx, int paused) {
    if (!ctx) return;
#ifdef _WIN32
    InterlockedExchange(&ctx->video_paused, paused ? 1 : 0);
#else
    __atomic_store_n(&ctx->video_paused, paused ? 1 : 0, __ATOMIC_SEQ_CST);
#endif
}

void holo_ff_hw_frame_unref(void* hw_frame) {
    AVFrame* f = (AVFrame*)hw_frame;
    if (f) av_frame_free(&f);
}

int holo_ff_hw_frame_copy_yuv(void* hw_frame, HoloFfEvent* out, void** out_sw_frame) {
    if (!hw_frame || !out || !out_sw_frame) return -1;
    *out_sw_frame = NULL;
    AVFrame* src = (AVFrame*)hw_frame;
    AVFrame* sw = av_frame_alloc();
    if (!sw) return -1;
    int is_hw_fmt = 0;
#ifdef _WIN32
    if (src->format == AV_PIX_FMT_D3D11) is_hw_fmt = 1;
#elif defined(__APPLE__)
    if (src->format == AV_PIX_FMT_VIDEOTOOLBOX) is_hw_fmt = 1;
#elif defined(__linux__) && !defined(__ANDROID__)
    if (src->format == AV_PIX_FMT_CUDA || src->format == AV_PIX_FMT_VAAPI) is_hw_fmt = 1;
#endif
    if (is_hw_fmt) {
#ifdef __APPLE__
        if (src->format == AV_PIX_FMT_VIDEOTOOLBOX && !src->hw_frames_ctx && src->data[3]) {
            if (apple_copy_cv_to_avframe((CVPixelBufferRef)src->data[3], sw) < 0) {
                av_frame_free(&sw);
                return -1;
            }
        } else
#endif
        if (av_hwframe_transfer_data(sw, src, 0) < 0) {
            av_frame_free(&sw);
            return -1;
        }
        sw->pts = src->pts;
        sw->best_effort_timestamp = src->best_effort_timestamp;
        sw->colorspace = src->colorspace;
        sw->color_range = src->color_range;
        sw->color_trc = src->color_trc;
    } else {
        if (av_frame_ref(sw, src) < 0) {
            av_frame_free(&sw);
            return -1;
        }
    }
    int fmt = sw->format;
    if (fmt != AV_PIX_FMT_NV12 && fmt != AV_PIX_FMT_P010LE &&
        fmt != AV_PIX_FMT_YUV420P && fmt != AV_PIX_FMT_YUVJ420P && fmt != AV_PIX_FMT_YUV420P10LE) {
        av_frame_free(&sw);
        return -1;
    }
    populate_yuv_event(sw, 0, out);
    *out_sw_frame = sw;
    return 0;
}

int holo_ff_vt_export_iosurface(void* hw_frame, HoloVtSurface* out) {
    if (!hw_frame || !out) return -1;
    memset(out, 0, sizeof(*out));
#ifdef __APPLE__
    AVFrame* f = (AVFrame*)hw_frame;
    if (f->format != AV_PIX_FMT_VIDEOTOOLBOX || !f->data[3]) return -1;
    CVPixelBufferRef cv = (CVPixelBufferRef)f->data[3];
    IOSurfaceRef surf = CVPixelBufferGetIOSurface(cv);
    if (!surf) return -1;
    if (IOSurfaceGetPlaneCount(surf) < 2) return -1;
    OSType pix = CVPixelBufferGetPixelFormatType(cv);
    int bpc = 0;
    if (pix == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
        pix == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange) {
        bpc = 8;
    } else if (pix == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
               pix == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange) {
        bpc = 10;
    } else {
        return -1;
    }
    out->iosurface = (void*)surf;
    out->w = f->width;
    out->h = f->height;
    out->surf_w = (int32_t)IOSurfaceGetWidthOfPlane(surf, 0);
    out->surf_h = (int32_t)IOSurfaceGetHeightOfPlane(surf, 0);
    out->uv_w = (int32_t)IOSurfaceGetWidthOfPlane(surf, 1);
    out->uv_h = (int32_t)IOSurfaceGetHeightOfPlane(surf, 1);
    out->bpc = bpc;
    return (out->surf_w > 0 && out->surf_h > 0 && out->uv_w > 0 && out->uv_h > 0) ? 0 : -1;
#else
    return -1;
#endif
}

void* holo_ff_vt_get_pixel_buffer(void* hw_frame) {
#ifdef __APPLE__
    if (!hw_frame) return NULL;
    AVFrame* f = (AVFrame*)hw_frame;
    if (f->format != AV_PIX_FMT_VIDEOTOOLBOX || !f->data[3]) return NULL;
    return (void*)f->data[3];
#else
    (void)hw_frame;
    return NULL;
#endif
}

int holo_ff_mediacodec_render(void* hw_frame, int64_t render_time_ns) {
#ifdef __ANDROID__
    if (!hw_frame) return -1;
    AVFrame* f = (AVFrame*)hw_frame;
    if (f->format != AV_PIX_FMT_MEDIACODEC || !f->data[3]) return -1;
    AVMediaCodecBuffer* buf = (AVMediaCodecBuffer*)f->data[3];
    if (render_time_ns > 0) {
        return av_mediacodec_render_buffer_at_time(buf, render_time_ns);
    } else if (render_time_ns == 0) {
        return av_mediacodec_release_buffer(buf, 1);
    } else {
        return av_mediacodec_release_buffer(buf, 0);
    }
#else
    (void)hw_frame;
    (void)render_time_ns;
    return -1;
#endif
}

int holo_ff_vaapi_export_dmabuf(void* hw_frame, HoloDmaBuf* out) {
    if (!hw_frame || !out) return -1;
    memset(out, 0, sizeof(*out));
    out->fd[0] = -1;
    out->fd[1] = -1;
#if defined(__linux__) && !defined(__ANDROID__)
    AVFrame* f = (AVFrame*)hw_frame;
    if (f->format != AV_PIX_FMT_VAAPI || !f->hw_frames_ctx) return -1;
    AVHWFramesContext* fc = (AVHWFramesContext*)f->hw_frames_ctx->data;
    if (!fc || !fc->device_ctx || !fc->device_ctx->hwctx) return -1;
    AVVAAPIDeviceContext* vactx = (AVVAAPIDeviceContext*)fc->device_ctx->hwctx;
    if (!vactx->display) return -1;
    VASurfaceID surf_id = (VASurfaceID)(uintptr_t)f->data[3];
    if (surf_id == VA_INVALID_SURFACE) return -1;

    // Wait for VAAPI hardware decode to complete before Vulkan samples the DMA-BUF.
    vaSyncSurface(vactx->display, surf_id);

    VADRMPRIMESurfaceDescriptor desc;
    memset(&desc, 0, sizeof(desc));
    VAStatus st = vaExportSurfaceHandle(
        vactx->display,
        surf_id,
        VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2,
        VA_EXPORT_SURFACE_READ_ONLY | VA_EXPORT_SURFACE_SEPARATE_LAYERS,
        &desc
    );
    if (st != VA_STATUS_SUCCESS) return -1;

    int bpc = 0;
    if (desc.fourcc == VA_FOURCC_NV12) {
        bpc = 8;
    } else if (desc.fourcc == VA_FOURCC_P010) {
        bpc = 10;
    }

    int ok = 0;
    if (bpc > 0 && desc.num_layers == 2 &&
        desc.layers[0].num_planes == 1 && desc.layers[1].num_planes == 1) {
        uint32_t obj0 = desc.layers[0].object_index[0];
        uint32_t obj1 = desc.layers[1].object_index[0];
        if (obj0 < desc.num_objects && obj1 < desc.num_objects) {
            int fd0 = dup(desc.objects[obj0].fd);
            int fd1 = dup(desc.objects[obj1].fd);
            if (fd0 >= 0 && fd1 >= 0) {
                out->fd[0] = fd0;
                out->fd[1] = fd1;
                out->modifier[0] = desc.objects[obj0].drm_format_modifier;
                out->modifier[1] = desc.objects[obj1].drm_format_modifier;
                out->stride[0] = desc.layers[0].pitch[0];
                out->stride[1] = desc.layers[1].pitch[0];
                out->offset[0] = desc.layers[0].offset[0];
                out->offset[1] = desc.layers[1].offset[0];
                out->w = f->width;
                out->h = f->height;
                out->surf_w = (int32_t)desc.width;
                out->surf_h = (int32_t)desc.height;
                out->bpc = bpc;
                ok = 1;
            } else {
                if (fd0 >= 0) close(fd0);
                if (fd1 >= 0) close(fd1);
            }
        }
    }

    for (uint32_t k = 0; k < desc.num_objects; k++) {
        if (desc.objects[k].fd >= 0) close(desc.objects[k].fd);
    }
    return ok ? 0 : -1;
#else
    return -1;
#endif
}

#ifdef _WIN32
struct HoloD3D11Blitter {
    ID3D11Device* dev;
    ID3D11DeviceContext* dctx;
    ID3D11VideoDevice* vdev;
    ID3D11VideoContext* vctx;
    ID3D11VideoContext1* vctx1;
    ID3D11VideoProcessorEnumerator* vpenum;
    ID3D11VideoProcessor* vp;
    ID3D11Texture2D* vp_tex;
    ID3D11VideoProcessorOutputView* vp_view;
    ID3D11Texture2D* out_tex[2];
    HANDLE shared_handle[2];
    ID3D11Query* done_query[2];
    uint64_t handle_gen[2];
    uint64_t next_gen;
    int cur_slot;
    int w;
    int h;
    int is_hdr;
};

static void blitter_reset(HoloD3D11Blitter* b) {
    if (!b) return;
    for (int i = 0; i < 2; i++) {
        if (b->done_query[i]) { ID3D11Query_Release(b->done_query[i]); b->done_query[i] = NULL; }
        if (b->shared_handle[i]) { CloseHandle(b->shared_handle[i]); b->shared_handle[i] = NULL; }
        if (b->out_tex[i]) { ID3D11Texture2D_Release(b->out_tex[i]); b->out_tex[i] = NULL; }
        b->handle_gen[i] = 0;
    }
    if (b->vp_view) { ID3D11VideoProcessorOutputView_Release(b->vp_view); b->vp_view = NULL; }
    if (b->vp_tex) { ID3D11Texture2D_Release(b->vp_tex); b->vp_tex = NULL; }
    if (b->vp) { ID3D11VideoProcessor_Release(b->vp); b->vp = NULL; }
    if (b->vpenum) { ID3D11VideoProcessorEnumerator_Release(b->vpenum); b->vpenum = NULL; }
    if (b->vctx1) { ID3D11VideoContext1_Release(b->vctx1); b->vctx1 = NULL; }
    if (b->vctx) { ID3D11VideoContext_Release(b->vctx); b->vctx = NULL; }
    if (b->vdev) { ID3D11VideoDevice_Release(b->vdev); b->vdev = NULL; }
    if (b->dctx) { ID3D11DeviceContext_Release(b->dctx); b->dctx = NULL; }
    if (b->dev) { ID3D11Device_Release(b->dev); b->dev = NULL; }
    b->cur_slot = 0;
    b->w = 0;
    b->h = 0;
    b->is_hdr = 0;
}

HoloD3D11Blitter* holo_ff_d3d11_blitter_create(void) {
    HoloD3D11Blitter* b = (HoloD3D11Blitter*)calloc(1, sizeof(HoloD3D11Blitter));
    if (b) b->next_gen = 1;
    return b;
}

void holo_ff_d3d11_blitter_destroy(HoloD3D11Blitter* b) {
    if (!b) return;
    blitter_reset(b);
    free(b);
}

int holo_ff_d3d11_blitter_blit_ex(HoloD3D11Blitter* b, void* hw_frame,
                                  int color_space, int color_trc, int full_range,
                                  void** out_device, void** out_tex,
                                  int* out_w, int* out_h) {
    if (!b || !hw_frame || !out_device || !out_tex || !out_w || !out_h) return -1;
    AVFrame* f = (AVFrame*)hw_frame;
    if (f->format != AV_PIX_FMT_D3D11 || !f->hw_frames_ctx || !f->data[0] || f->width <= 0 || f->height <= 0) {
        return -1;
    }
    AVHWFramesContext* fctx = (AVHWFramesContext*)f->hw_frames_ctx->data;
    if (!fctx || !fctx->device_ctx || !fctx->device_ctx->hwctx) return -1;
    AVD3D11VADeviceContext* d3d = (AVD3D11VADeviceContext*)fctx->device_ctx->hwctx;
    if (!d3d->device || !d3d->device_context || !d3d->video_device || !d3d->video_context) return -1;

    int w = f->width;
    int h = f->height;
    int want_hdr = (color_trc > 0) ? 1 : 0;
    DXGI_FORMAT out_fmt = want_hdr ? DXGI_FORMAT_R10G10B10A2_UNORM : DXGI_FORMAT_R8G8B8A8_UNORM;
    int lock_taken = 0;
    if (d3d->lock) {
        d3d->lock(d3d->lock_ctx);
        lock_taken = 1;
    }

    int rc = -1;
    ID3D11VideoProcessorInputView* in_view = NULL;

    if (b->dev != d3d->device || b->w != w || b->h != h || b->is_hdr != want_hdr) {
        blitter_reset(b);
        b->dev = d3d->device;
        b->dctx = d3d->device_context;
        b->vdev = d3d->video_device;
        b->vctx = d3d->video_context;
        ID3D11Device_AddRef(b->dev);
        ID3D11DeviceContext_AddRef(b->dctx);
        ID3D11VideoDevice_AddRef(b->vdev);
        ID3D11VideoContext_AddRef(b->vctx);
        (void)ID3D11VideoContext_QueryInterface(b->vctx, &HOLO_IID_ID3D11VideoContext1, (void**)&b->vctx1);
        if (want_hdr && !b->vctx1) {
            goto fail_cleanup;
        }

        D3D11_VIDEO_PROCESSOR_CONTENT_DESC cdesc;
        memset(&cdesc, 0, sizeof(cdesc));
        cdesc.InputFrameFormat = D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE;
        cdesc.InputFrameRate.Numerator = 24000;
        cdesc.InputFrameRate.Denominator = 1001;
        cdesc.InputWidth = (UINT)w;
        cdesc.InputHeight = (UINT)h;
        cdesc.OutputFrameRate.Numerator = 24000;
        cdesc.OutputFrameRate.Denominator = 1001;
        cdesc.OutputWidth = (UINT)w;
        cdesc.OutputHeight = (UINT)h;
        cdesc.Usage = D3D11_VIDEO_USAGE_PLAYBACK_NORMAL;

        if (FAILED(ID3D11VideoDevice_CreateVideoProcessorEnumerator(b->vdev, &cdesc, &b->vpenum)) || !b->vpenum) {
            goto fail_cleanup;
        }
        if (FAILED(ID3D11VideoDevice_CreateVideoProcessor(b->vdev, b->vpenum, 0, &b->vp)) || !b->vp) {
            goto fail_cleanup;
        }

        D3D11_TEXTURE2D_DESC vdesc;
        memset(&vdesc, 0, sizeof(vdesc));
        vdesc.Width = (UINT)w;
        vdesc.Height = (UINT)h;
        vdesc.MipLevels = 1;
        vdesc.ArraySize = 1;
        vdesc.Format = out_fmt;
        vdesc.SampleDesc.Count = 1;
        vdesc.Usage = D3D11_USAGE_DEFAULT;
        vdesc.BindFlags = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
        vdesc.MiscFlags = 0;
        if (FAILED(ID3D11Device_CreateTexture2D(b->dev, &vdesc, NULL, &b->vp_tex)) || !b->vp_tex) {
            goto fail_cleanup;
        }
        D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC ovd;
        memset(&ovd, 0, sizeof(ovd));
        ovd.ViewDimension = D3D11_VPOV_DIMENSION_TEXTURE2D;
        ovd.Texture2D.MipSlice = 0;
        if (FAILED(ID3D11VideoDevice_CreateVideoProcessorOutputView(b->vdev, (ID3D11Resource*)b->vp_tex, b->vpenum, &ovd, &b->vp_view)) || !b->vp_view) {
            goto fail_cleanup;
        }

        for (int i = 0; i < 2; i++) {
            D3D11_TEXTURE2D_DESC tdesc;
            memset(&tdesc, 0, sizeof(tdesc));
            tdesc.Width = (UINT)w;
            tdesc.Height = (UINT)h;
            tdesc.MipLevels = 1;
            tdesc.ArraySize = 1;
            tdesc.Format = out_fmt;
            tdesc.SampleDesc.Count = 1;
            tdesc.Usage = D3D11_USAGE_DEFAULT;
            tdesc.BindFlags = D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET;
            tdesc.MiscFlags = D3D11_RESOURCE_MISC_SHARED_NTHANDLE | D3D11_RESOURCE_MISC_SHARED;

            if (FAILED(ID3D11Device_CreateTexture2D(b->dev, &tdesc, NULL, &b->out_tex[i])) || !b->out_tex[i]) {
                tdesc.MiscFlags = D3D11_RESOURCE_MISC_SHARED_NTHANDLE;
                if (FAILED(ID3D11Device_CreateTexture2D(b->dev, &tdesc, NULL, &b->out_tex[i])) || !b->out_tex[i]) {
                    tdesc.MiscFlags = 0;
                    if (FAILED(ID3D11Device_CreateTexture2D(b->dev, &tdesc, NULL, &b->out_tex[i])) || !b->out_tex[i]) {
                        goto fail_cleanup;
                    }
                }
            }

            if (tdesc.MiscFlags & D3D11_RESOURCE_MISC_SHARED_NTHANDLE) {
                IDXGIResource1* res1 = NULL;
                if (SUCCEEDED(ID3D11Texture2D_QueryInterface(b->out_tex[i], &HOLO_IID_IDXGIResource1, (void**)&res1)) && res1) {
                    HANDLE h_shared = NULL;
                    if (SUCCEEDED(IDXGIResource1_CreateSharedHandle(res1, NULL, DXGI_SHARED_RESOURCE_READ, NULL, &h_shared)) && h_shared) {
                        b->shared_handle[i] = h_shared;
                        b->handle_gen[i] = ++b->next_gen;
                    }
                    IDXGIResource1_Release(res1);
                }
            }

            if (b->shared_handle[i]) {
                D3D11_QUERY_DESC qd;
                memset(&qd, 0, sizeof(qd));
                qd.Query = D3D11_QUERY_EVENT;
                ID3D11Query* q = NULL;
                if (SUCCEEDED(ID3D11Device_CreateQuery(b->dev, &qd, &q)) && q) {
                    b->done_query[i] = q;
                }
            }
        }
        b->cur_slot = 0;
        b->w = w;
        b->h = h;
        b->is_hdr = want_hdr;
    } else {
        b->cur_slot = (b->cur_slot + 1) & 1;
    }

    int slot = b->cur_slot;

    RECT rect;
    rect.left = 0;
    rect.top = 0;
    rect.right = w;
    rect.bottom = h;
    ID3D11VideoContext_VideoProcessorSetStreamSourceRect(b->vctx, b->vp, 0, TRUE, &rect);
    ID3D11VideoContext_VideoProcessorSetStreamDestRect(b->vctx, b->vp, 0, TRUE, &rect);
    ID3D11VideoContext_VideoProcessorSetOutputTargetRect(b->vctx, b->vp, TRUE, &rect);
    ID3D11VideoContext_VideoProcessorSetStreamAutoProcessingMode(b->vctx, b->vp, 0, FALSE);
    ID3D11VideoContext_VideoProcessorSetStreamFrameFormat(b->vctx, b->vp, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);

    if (want_hdr && b->vctx1) {
        DXGI_COLOR_SPACE_TYPE in_cs = (color_trc == HOLO_FF_TRC_HLG)
            ? DXGI_COLOR_SPACE_YCBCR_STUDIO_GHLG_TOPLEFT_P2020
            : DXGI_COLOR_SPACE_YCBCR_STUDIO_G2084_LEFT_P2020;
        // Preserve full 10-bit BT.2020 PQ in R10G10B10A2 so our Vulkan WGSL shader applies our
        // exact PQ/BT.2020->BT.709 tone-mapping curve; for HLG let D3D11 convert to sRGB/BT.709.
        DXGI_COLOR_SPACE_TYPE out_cs = (color_trc == HOLO_FF_TRC_HLG)
            ? DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
            : DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
        ID3D11VideoContext1_VideoProcessorSetStreamColorSpace1(b->vctx1, b->vp, 0, in_cs);
        ID3D11VideoContext1_VideoProcessorSetOutputColorSpace1(b->vctx1, b->vp, out_cs);
    } else {
        D3D11_VIDEO_PROCESSOR_COLOR_SPACE scs;
        memset(&scs, 0, sizeof(scs));
        scs.Usage = 0;
        scs.RGB_Range = 0;
        scs.YCbCr_Matrix = (color_space != HOLO_FF_CS_BT601) ? 1 : 0;
        scs.YCbCr_xvYCC = 0;
        scs.Nominal_Range = full_range ? 2 : 1;
        ID3D11VideoContext_VideoProcessorSetStreamColorSpace(b->vctx, b->vp, 0, &scs);

        D3D11_VIDEO_PROCESSOR_COLOR_SPACE ocs;
        memset(&ocs, 0, sizeof(ocs));
        ocs.Usage = 0;
        ocs.RGB_Range = 0;
        ocs.YCbCr_Matrix = 1;
        ocs.Nominal_Range = 2; // full 0-255 RGB
        ID3D11VideoContext_VideoProcessorSetOutputColorSpace(b->vctx, b->vp, &ocs);
    }

    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC ivd;
    memset(&ivd, 0, sizeof(ivd));
    ivd.FourCC = 0;
    ivd.ViewDimension = D3D11_VPIV_DIMENSION_TEXTURE2D;
    ivd.Texture2D.MipSlice = 0;
    ivd.Texture2D.ArraySlice = (UINT)(uintptr_t)f->data[1];

    if (FAILED(ID3D11VideoDevice_CreateVideoProcessorInputView(b->vdev, (ID3D11Resource*)f->data[0], b->vpenum, &ivd, &in_view)) || !in_view) {
        goto fail_cleanup;
    }

    D3D11_VIDEO_PROCESSOR_STREAM stream;
    memset(&stream, 0, sizeof(stream));
    stream.Enable = TRUE;
    stream.OutputIndex = 0;
    stream.pInputSurface = in_view;

    if (FAILED(ID3D11VideoContext_VideoProcessorBlt(b->vctx, b->vp, b->vp_view, 0, 1, &stream))) {
        goto fail_cleanup;
    }
    // Copy from private VideoProcessor target into the shared NT-handle texture on the 3D queue so
    // D3D11 enforces a hardware cross-engine dependency before End(done_query) & Vulkan reads it.
    ID3D11DeviceContext_CopyResource(b->dctx, (ID3D11Resource*)b->out_tex[slot], (ID3D11Resource*)b->vp_tex);
    if (b->shared_handle[slot] && b->done_query[slot]) {
        ID3D11DeviceContext_End(b->dctx, (ID3D11Asynchronous*)b->done_query[slot]);
    }
    ID3D11DeviceContext_Flush(b->dctx);
    if (b->shared_handle[slot] && b->done_query[slot]) {
        BOOL done = FALSE;
        ULONGLONG t0 = GetTickCount64();
        for (int spin = 0; ; spin++) {
            HRESULT qhr = ID3D11DeviceContext_GetData(b->dctx, (ID3D11Asynchronous*)b->done_query[slot], &done, sizeof(done), 0);
            if (qhr == S_OK && done) break;
            if (qhr != S_OK && qhr != S_FALSE) break;
            if (GetTickCount64() - t0 >= 50) break;
            Sleep(spin < 2 ? 0 : 1);
        }
    }

    *out_device = (void*)b->dev;
    *out_tex = (void*)b->out_tex[slot];
    *out_w = b->w;
    *out_h = b->h;
    rc = 0;

fail_cleanup:
    if (in_view) ID3D11VideoProcessorInputView_Release(in_view);
    if (rc != 0) blitter_reset(b);
    if (lock_taken && d3d->unlock) d3d->unlock(d3d->lock_ctx);
    return rc;
}

int holo_ff_d3d11_blitter_blit(HoloD3D11Blitter* b, void* hw_frame,
                               int bt2020, int full_range,
                               void** out_device, void** out_tex,
                               int* out_w, int* out_h) {
    return holo_ff_d3d11_blitter_blit_ex(
        b, hw_frame, bt2020 ? HOLO_FF_CS_BT2020 : HOLO_FF_CS_BT709, HOLO_FF_TRC_SDR, full_range,
        out_device, out_tex, out_w, out_h
    );
}

void* holo_ff_d3d11_blitter_shared_handle(HoloD3D11Blitter* b) {
    return b ? (void*)b->shared_handle[b->cur_slot & 1] : NULL;
}

uint64_t holo_ff_d3d11_blitter_shared_handle_gen(HoloD3D11Blitter* b) {
    return b ? b->handle_gen[b->cur_slot & 1] : 0;
}
#else
struct HoloD3D11Blitter { int dummy; };
HoloD3D11Blitter* holo_ff_d3d11_blitter_create(void) { return NULL; }
void holo_ff_d3d11_blitter_destroy(HoloD3D11Blitter* b) { (void)b; }
int holo_ff_d3d11_blitter_blit(HoloD3D11Blitter* b, void* hw_frame, int bt2020, int full_range,
                               void** out_device, void** out_tex, int* out_w, int* out_h) {
    (void)b; (void)hw_frame; (void)bt2020; (void)full_range;
    (void)out_device; (void)out_tex; (void)out_w; (void)out_h;
    return -1;
}
int holo_ff_d3d11_blitter_blit_ex(HoloD3D11Blitter* b, void* hw_frame,
                                  int color_space, int color_trc, int full_range,
                                  void** out_device, void** out_tex, int* out_w, int* out_h) {
    (void)b; (void)hw_frame; (void)color_space; (void)color_trc; (void)full_range;
    (void)out_device; (void)out_tex; (void)out_w; (void)out_h;
    return -1;
}
void* holo_ff_d3d11_blitter_shared_handle(HoloD3D11Blitter* b) { (void)b; return NULL; }
uint64_t holo_ff_d3d11_blitter_shared_handle_gen(HoloD3D11Blitter* b) { (void)b; return 0; }
#endif

#if defined(__linux__) && !defined(__ANDROID__)
typedef CUresult (*PfnCuCtxPushCurrent)(CUcontext);
typedef CUresult (*PfnCuCtxPopCurrent)(CUcontext*);
typedef CUresult (*PfnCuImportExternalMemory)(CUexternalMemory*, const CUDA_EXTERNAL_MEMORY_HANDLE_DESC*);
typedef CUresult (*PfnCuExternalMemoryGetMappedBuffer)(CUdeviceptr*, CUexternalMemory, const CUDA_EXTERNAL_MEMORY_BUFFER_DESC*);
typedef CUresult (*PfnCuDestroyExternalMemory)(CUexternalMemory);
typedef CUresult (*PfnCuMemFree)(CUdeviceptr);
typedef CUresult (*PfnCuMemcpy2DAsync)(const CUDA_MEMCPY2D*, CUstream);
typedef CUresult (*PfnCuStreamSynchronize)(CUstream);

struct HoloCudaBridge {
    void* dl;
    PfnCuCtxPushCurrent push_ctx;
    PfnCuCtxPopCurrent pop_ctx;
    PfnCuImportExternalMemory import_ext_mem;
    PfnCuExternalMemoryGetMappedBuffer map_ext_buf;
    PfnCuDestroyExternalMemory destroy_ext_mem;
    PfnCuMemFree mem_free;
    PfnCuMemcpy2DAsync memcpy2d_async;
    PfnCuStreamSynchronize stream_sync;

    AVBufferRef* hw_device_ref;
    CUcontext cuda_ctx;
    CUexternalMemory ext_mem;
    CUdeviceptr dev_ptr;
    uint64_t vk_gen;
    uint64_t mapped_size;
};

static void cuda_bridge_release_mapping(HoloCudaBridge* b) {
    if (!b || !b->cuda_ctx) return;
    CUcontext old_ctx = NULL;
    if (b->push_ctx(b->cuda_ctx) == CUDA_SUCCESS) {
        if (b->dev_ptr) {
            b->mem_free(b->dev_ptr);
            b->dev_ptr = 0;
        }
        if (b->ext_mem) {
            b->destroy_ext_mem(b->ext_mem);
            b->ext_mem = NULL;
        }
        b->pop_ctx(&old_ctx);
    }
    b->cuda_ctx = NULL;
    av_buffer_unref(&b->hw_device_ref);
    b->vk_gen = 0;
    b->mapped_size = 0;
}

HoloCudaBridge* holo_ff_cuda_bridge_create(void) {
    void* dl = dlopen("libcuda.so.1", RTLD_LAZY | RTLD_NOLOAD);
    if (!dl) dl = dlopen("libcuda.so.1", RTLD_LAZY);
    if (!dl) return NULL;
    HoloCudaBridge* b = (HoloCudaBridge*)calloc(1, sizeof(HoloCudaBridge));
    if (!b) {
        dlclose(dl);
        return NULL;
    }
    b->dl = dl;
    b->push_ctx = (PfnCuCtxPushCurrent)dlsym(dl, "cuCtxPushCurrent_v2");
    b->pop_ctx = (PfnCuCtxPopCurrent)dlsym(dl, "cuCtxPopCurrent_v2");
    b->import_ext_mem = (PfnCuImportExternalMemory)dlsym(dl, "cuImportExternalMemory");
    b->map_ext_buf = (PfnCuExternalMemoryGetMappedBuffer)dlsym(dl, "cuExternalMemoryGetMappedBuffer");
    b->destroy_ext_mem = (PfnCuDestroyExternalMemory)dlsym(dl, "cuDestroyExternalMemory");
    b->mem_free = (PfnCuMemFree)dlsym(dl, "cuMemFree_v2");
    b->memcpy2d_async = (PfnCuMemcpy2DAsync)dlsym(dl, "cuMemcpy2DAsync_v2");
    b->stream_sync = (PfnCuStreamSynchronize)dlsym(dl, "cuStreamSynchronize");
    if (!b->push_ctx || !b->pop_ctx || !b->import_ext_mem || !b->map_ext_buf ||
        !b->destroy_ext_mem || !b->mem_free || !b->memcpy2d_async || !b->stream_sync) {
        dlclose(dl);
        free(b);
        return NULL;
    }
    return b;
}

void holo_ff_cuda_bridge_destroy(HoloCudaBridge* b) {
    if (!b) return;
    cuda_bridge_release_mapping(b);
    if (b->dl) dlclose(b->dl);
    free(b);
}

int holo_ff_cuda_bridge_copy(HoloCudaBridge* b, void* hw_frame,
                             int vk_opaque_fd, uint64_t vk_mem_size, uint64_t vk_gen,
                             uint32_t y_pitch, uint64_t uv_offset, uint32_t uv_pitch) {
    if (!b || !hw_frame || vk_opaque_fd < 0 || vk_mem_size == 0 || vk_gen == 0) return -1;
    AVFrame* f = (AVFrame*)hw_frame;
    if (f->format != AV_PIX_FMT_CUDA || !f->hw_frames_ctx || !f->data[0] || !f->data[1]) return -1;
    AVHWFramesContext* fc = (AVHWFramesContext*)f->hw_frames_ctx->data;
    if (!fc || !fc->device_ctx || !fc->device_ctx->hwctx) return -1;
    AVCUDADeviceContext* cctx = (AVCUDADeviceContext*)fc->device_ctx->hwctx;
    if (!cctx->cuda_ctx) return -1;

    int bpp = (fc->sw_format == AV_PIX_FMT_P010LE) ? 2 : 1;
    int w = f->width;
    int h = f->height;
    int uv_w = (w + 1) / 2;
    int uv_h = (h + 1) / 2;
    if (w <= 0 || h <= 0) return -1;
    if (uv_offset + (uint64_t)uv_pitch * (uint64_t)uv_h > vk_mem_size) return -1;

    if (b->vk_gen != vk_gen || b->cuda_ctx != cctx->cuda_ctx || b->mapped_size != vk_mem_size) {
        cuda_bridge_release_mapping(b);
        CUcontext old_ctx = NULL;
        if (b->push_ctx(cctx->cuda_ctx) != CUDA_SUCCESS) return -1;
        int dup_fd = dup(vk_opaque_fd);
        if (dup_fd < 0) {
            b->pop_ctx(&old_ctx);
            return -1;
        }
        CUDA_EXTERNAL_MEMORY_HANDLE_DESC hdesc;
        memset(&hdesc, 0, sizeof(hdesc));
        hdesc.type = CU_EXTERNAL_MEMORY_HANDLE_TYPE_OPAQUE_FD;
        hdesc.handle.fd = dup_fd;
        hdesc.size = vk_mem_size;
        CUexternalMemory em = NULL;
        if (b->import_ext_mem(&em, &hdesc) != CUDA_SUCCESS || !em) {
            close(dup_fd);
            b->pop_ctx(&old_ctx);
            return -1;
        }
        // CUDA owns `dup_fd` after a successful cuImportExternalMemory.
        CUDA_EXTERNAL_MEMORY_BUFFER_DESC bdesc;
        memset(&bdesc, 0, sizeof(bdesc));
        bdesc.offset = 0;
        bdesc.size = vk_mem_size;
        CUdeviceptr dptr = 0;
        if (b->map_ext_buf(&dptr, em, &bdesc) != CUDA_SUCCESS || !dptr) {
            b->destroy_ext_mem(em);
            b->pop_ctx(&old_ctx);
            return -1;
        }
        b->pop_ctx(&old_ctx);
        b->hw_device_ref = fc->device_ref ? av_buffer_ref(fc->device_ref) : NULL;
        b->cuda_ctx = cctx->cuda_ctx;
        b->ext_mem = em;
        b->dev_ptr = dptr;
        b->vk_gen = vk_gen;
        b->mapped_size = vk_mem_size;
    }

    CUcontext old_ctx = NULL;
    if (b->push_ctx(cctx->cuda_ctx) != CUDA_SUCCESS) return -1;

    CUDA_MEMCPY2D cpy;
    memset(&cpy, 0, sizeof(cpy));
    cpy.srcMemoryType = CU_MEMORYTYPE_DEVICE;
    cpy.srcDevice = (CUdeviceptr)f->data[0];
    cpy.srcPitch = (size_t)f->linesize[0];
    cpy.dstMemoryType = CU_MEMORYTYPE_DEVICE;
    cpy.dstDevice = b->dev_ptr;
    cpy.dstPitch = (size_t)y_pitch;
    cpy.WidthInBytes = (size_t)w * (size_t)bpp;
    cpy.Height = (size_t)h;
    CUresult r0 = b->memcpy2d_async(&cpy, cctx->stream);

    memset(&cpy, 0, sizeof(cpy));
    cpy.srcMemoryType = CU_MEMORYTYPE_DEVICE;
    cpy.srcDevice = (CUdeviceptr)f->data[1];
    cpy.srcPitch = (size_t)f->linesize[1];
    cpy.dstMemoryType = CU_MEMORYTYPE_DEVICE;
    cpy.dstDevice = b->dev_ptr + uv_offset;
    cpy.dstPitch = (size_t)uv_pitch;
    cpy.WidthInBytes = (size_t)uv_w * 2u * (size_t)bpp;
    cpy.Height = (size_t)uv_h;
    CUresult r1 = (r0 == CUDA_SUCCESS) ? b->memcpy2d_async(&cpy, cctx->stream) : r0;
    CUresult r2 = (r1 == CUDA_SUCCESS) ? b->stream_sync(cctx->stream) : r1;

    b->pop_ctx(&old_ctx);
    return (r2 == CUDA_SUCCESS) ? 0 : -1;
}
#else
struct HoloCudaBridge { int dummy; };
HoloCudaBridge* holo_ff_cuda_bridge_create(void) { return NULL; }
void holo_ff_cuda_bridge_destroy(HoloCudaBridge* b) { (void)b; }
int holo_ff_cuda_bridge_copy(HoloCudaBridge* b, void* hw_frame,
                             int vk_opaque_fd, uint64_t vk_mem_size, uint64_t vk_gen,
                             uint32_t y_pitch, uint64_t uv_offset, uint32_t uv_pitch) {
    (void)b; (void)hw_frame; (void)vk_opaque_fd; (void)vk_mem_size; (void)vk_gen;
    (void)y_pitch; (void)uv_offset; (void)uv_pitch;
    return -1;
}
#endif

static int ensure_swr(HoloFf* ctx, AVFrame* af) {
    if (ctx->swr && ctx->swr_rate == af->sample_rate && ctx->swr_fmt == af->format &&
        av_channel_layout_compare(&ctx->swr_ch, &af->ch_layout) == 0) {
        return 0;
    }
    free_swr(ctx);
    AVChannelLayout out_ch;
    av_channel_layout_default(&out_ch, 2);
    AVChannelLayout in_ch = af->ch_layout;
    AVChannelLayout fallback_ch;
    int used_fallback = 0;
    if (in_ch.nb_channels <= 0) {
        av_channel_layout_default(&fallback_ch, 2);
        in_ch = fallback_ch;
        used_fallback = 1;
    }
    int r = swr_alloc_set_opts2(&ctx->swr, &out_ch, AV_SAMPLE_FMT_FLT, 48000,
                                &in_ch, (enum AVSampleFormat)af->format, af->sample_rate > 0 ? af->sample_rate : 48000,
                                0, NULL);
    av_channel_layout_uninit(&out_ch);
    if (used_fallback) av_channel_layout_uninit(&fallback_ch);
    if (r < 0 || !ctx->swr) return -1;
    if (swr_init(ctx->swr) < 0) {
        swr_free(&ctx->swr);
        return -1;
    }
    if (av_channel_layout_copy(&ctx->swr_ch, &af->ch_layout) < 0) {
        swr_free(&ctx->swr);
        return -1;
    }
    ctx->swr_init = 1;
    ctx->swr_rate = af->sample_rate;
    ctx->swr_fmt = af->format;
    return 0;
}

static int emit_audio_frame(HoloFf* ctx, AVFrame* af, HoloFfEvent* out) {
    if (ensure_swr(ctx, af) < 0) return -1;
    int max_out = swr_get_out_samples(ctx->swr, af->nb_samples);
    if (max_out < 0) return -1;
    max_out += 64;
    int need_floats = max_out * 2;
    if (need_floats > ctx->pcm_cap_floats) {
        float* nb = (float*)realloc(ctx->pcm_buf, (size_t)need_floats * sizeof(float));
        if (!nb) return -1;
        ctx->pcm_buf = nb;
        ctx->pcm_cap_floats = need_floats;
    }
    uint8_t* dst_ptr = (uint8_t*)ctx->pcm_buf;
    int converted = swr_convert(ctx->swr, &dst_ptr, max_out,
                                (const uint8_t* const*)af->extended_data, af->nb_samples);
    if (converted < 0) return -1;
    memset(out, 0, sizeof(*out));
    out->kind = HOLO_FF_EVENT_AUDIO_PCM;
    AVStream* st = ctx->fmt->streams[ctx->selected_audio_idx];
    int64_t pts = (af->best_effort_timestamp != AV_NOPTS_VALUE) ? af->best_effort_timestamp : af->pts;
    int64_t ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_apts_ms);
    ctx->last_apts_ms = ms + (converted * 1000LL) / 48000LL;
    out->pts_ms = ms;
    out->data = (const uint8_t*)ctx->pcm_buf;
    out->data_len = converted * 2 * (int)sizeof(float);
    out->audio_frames = converted;
    return 0;
}

static int copy_pkt_data(HoloFf* ctx, const uint8_t* src, int len) {
    if (len < 0) return -1;
    if (len > ctx->pkt_buf_cap) {
        int cap = len + 256;
        uint8_t* b = (uint8_t*)realloc(ctx->pkt_buf, (size_t)cap);
        if (!b) return -1;
        ctx->pkt_buf = b;
        ctx->pkt_buf_cap = cap;
    }
    if (len > 0) memcpy(ctx->pkt_buf, src, (size_t)len);
    return 0;
}

static int try_fallback_sw_video(HoloFf* ctx, char* err, int err_len) {
    if (!ctx->hwaccel_active || ctx->hw_frames_decoded > 0 || ctx->hw_fallback_tried) return 0;
    if (ctx->video_idx < 0 || (unsigned)ctx->video_idx >= ctx->fmt->nb_streams) return 0;
    AVStream* st = ctx->fmt->streams[ctx->video_idx];
    ctx->hw_fallback_tried = 1;
#ifdef __APPLE__
    apple_vt_av1_close(ctx);
#endif
    free_video_decoder(ctx);
    ctx->hwaccel_active = 0;
    if (st->codecpar->codec_id == AV_CODEC_ID_AV1) {
#if !(defined(__APPLE__) && TARGET_OS_IPHONE)
        if (avcodec_find_decoder_by_name("libdav1d") != NULL &&
            open_video_decoder(ctx, ctx->video_idx, 0, err, err_len) == 0) {
            ctx->video_is_av1 = 0;
            holo_ff_seek(ctx, ctx->start_ms);
            return 1;
        }
#endif
        ctx->video_is_av1 = 1;
        holo_ff_seek(ctx, ctx->start_ms);
        return 1;
    }
    if (open_video_decoder(ctx, ctx->video_idx, 0, err, err_len) < 0) return -1;
    holo_ff_seek(ctx, ctx->start_ms);
    return 1;
}

// Mid-playback hardware decoder recovery: iOS VideoToolbox returns `kVTInvalidSessionErr`
// (-12903) after Notification Center / Control Center / background transitions, and
// Android MediaCodec / Windows D3D11VA / Linux VAAPI/CUDA can similarly lose their HW
// decode session mid-stream. Recreate the HW decoder (or fall back to SW) at `last_vpts_ms`
// instead of failing the stream and causing the UI to switch to another server/video.
static int try_recover_hw_video(HoloFf* ctx, char* err, int err_len) {
    if (!ctx->hwaccel_active || ctx->hw_frames_decoded <= 0 || ctx->hw_recover_count >= 3) return 0;
    if (ctx->video_idx < 0 || (unsigned)ctx->video_idx >= ctx->fmt->nb_streams) return 0;
    AVStream* st = ctx->fmt->streams[ctx->video_idx];
    ctx->hw_recover_count++;
    int64_t resume_ms = ctx->last_vpts_ms > 0 ? ctx->last_vpts_ms : ctx->start_ms;
#ifdef __APPLE__
    int was_vt_av1 = ctx->vt_av1.active;
    apple_vt_av1_close(ctx);
#endif
    free_video_decoder(ctx);

    // Refresh platform HW device context cleanly before reopening the HW decoder.
#ifdef _WIN32
    if (ctx->hw_device_ctx) av_buffer_unref(&ctx->hw_device_ctx);
    int hw_ready = (!hwdec_disabled() &&
        av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_D3D11VA, NULL, NULL, 0) >= 0 &&
        ctx->hw_device_ctx && d3d11_can_decode(ctx->hw_device_ctx, st->codecpar));
#elif defined(__APPLE__)
    if (ctx->hw_device_ctx) av_buffer_unref(&ctx->hw_device_ctx);
    int hw_ready = 0;
    if (was_vt_av1 || st->codecpar->codec_id == AV_CODEC_ID_AV1) {
        hw_ready = (!hwdec_disabled() && VTIsHardwareDecodeSupported(0x61763031u)) ? 1 : 0;
    } else {
        hw_ready = (!hwdec_disabled() &&
            av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_VIDEOTOOLBOX, NULL, NULL, 0) >= 0 &&
            ctx->hw_device_ctx);
    }
#elif defined(__ANDROID__)
    int hw_ready = (!hwdec_disabled() && android_mediacodec_name(st->codecpar->codec_id) != NULL);
#elif defined(__linux__) && !defined(__ANDROID__)
    int hw_ready = 0;
    if (ctx->hw_device_ctx) av_buffer_unref(&ctx->hw_device_ctx);
    if (!hwdec_disabled()) {
        if (ctx->hw_pix_fmt == AV_PIX_FMT_CUDA &&
            av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_CUDA, NULL, NULL, 0) >= 0 &&
            ctx->hw_device_ctx) {
            hw_ready = 1;
        } else if (ctx->hw_pix_fmt == AV_PIX_FMT_VAAPI) {
            const char* nodes[] = { "/dev/dri/renderD128", "/dev/dri/renderD129", NULL };
            for (int ni = 0; ni < 3; ni++) {
                if (av_hwdevice_ctx_create(&ctx->hw_device_ctx, AV_HWDEVICE_TYPE_VAAPI, nodes[ni], NULL, 0) >= 0 &&
                    ctx->hw_device_ctx) {
                    hw_ready = 1;
                    break;
                }
            }
        }
    }
#else
    int hw_ready = 0;
#endif

    char rerr[256];
    rerr[0] = '\0';
    int opened = 0;
#ifdef __APPLE__
    if (hw_ready && st->codecpar->codec_id == AV_CODEC_ID_AV1 && apple_vt_av1_open(ctx, st) == 0) {
        ctx->hwaccel_active = 1;
        opened = 1;
    } else
#endif
    if (hw_ready && open_video_decoder(ctx, ctx->video_idx, 1, rerr, sizeof(rerr)) == 0) {
        ctx->hwaccel_active = 1;
        opened = 1;
    } else {
        ctx->hwaccel_active = 0;
        if (st->codecpar->codec_id == AV_CODEC_ID_AV1) {
#if !(defined(__APPLE__) && TARGET_OS_IPHONE)
            if (avcodec_find_decoder_by_name("libdav1d") != NULL &&
                open_video_decoder(ctx, ctx->video_idx, 0, err, err_len) == 0) {
                ctx->video_is_av1 = 0;
                opened = 1;
            } else
#endif
            {
                ctx->video_is_av1 = 1;
                opened = 1;
            }
        } else if (open_video_decoder(ctx, ctx->video_idx, 0, err, err_len) == 0) {
            opened = 1;
        }
    }
    if (!opened) return -1;

    // Seek back to the nearest keyframe at `resume_ms` so the fresh decoder starts cleanly;
    // on non-seekable streams keep reading forward from the next keyframe.
    if (holo_ff_seek(ctx, resume_ms) < 0) {
        av_packet_unref(ctx->pkt);
        av_packet_unref(ctx->pending_pkt);
        ctx->has_buffered_av_pkt = 0;
        if (ctx->vdec) avcodec_flush_buffers(ctx->vdec);
        ctx->flushing_v = 0;
        ctx->eof_input = 0;
    }
    return 1;
}

int holo_ff_read(HoloFf* ctx, HoloFfEvent* out, char* err, int err_len) {
    if (!ctx || !ctx->fmt || !out) return -1;
    clear_last_ff_err();
    // Release any previous zero-copy video frame whose pointers were valid until this call.
    av_frame_unref(ctx->vframe);
    av_frame_unref(ctx->hw_sw_frame);

    for (;;) {
        if (interrupt_cb(ctx)) {
            set_err(err, err_len, "aborted");
            memset(out, 0, sizeof(*out));
            out->kind = HOLO_FF_EVENT_ERROR;
            return -1;
        }

#ifdef _WIN32
        int v_paused = (!ctx->eof_input && InterlockedCompareExchange(&ctx->video_paused, 0, 0) != 0);
#else
        int v_paused = (!ctx->eof_input && __atomic_load_n(&ctx->video_paused, __ATOMIC_SEQ_CST) != 0);
#endif

        // 1. Drain any ready decoded audio frames FIRST (instant non-blocking CPU decode so
        // MediaCodec's 8ms output dequeue timeout never stalls audio or causes AAudio underruns).
        if (ctx->adec) {
            int r = avcodec_receive_frame(ctx->adec, ctx->aframe);
            if (r == 0) {
                int er = emit_audio_frame(ctx, ctx->aframe, out);
                av_frame_unref(ctx->aframe);
                if (er < 0) {
                    set_err(err, err_len, "audio resample failed");
                    out->kind = HOLO_FF_EVENT_ERROR;
                    return -1;
                }
                if (out->audio_frames > 0) return 0;
                continue;
            } else if (r != AVERROR(EAGAIN) && r != AVERROR_EOF) {
                av_frame_unref(ctx->aframe);
                set_av_err(err, err_len, "audio decode", r);
                out->kind = HOLO_FF_EVENT_ERROR;
                return -1;
            }
        }

        // 2. Drain any ready decoded video frames (unless video output is paused to bound HW
        // Surface buffers while continuing to demux interleaved audio, or vdec just returned EAGAIN).
#ifdef __APPLE__
        if (!v_paused && ctx->vt_av1.active) {
            CVPixelBufferRef cv = NULL;
            int64_t raw_pts = AV_NOPTS_VALUE;
            if (apple_vt_av1_pop(ctx, &cv, &raw_pts)) {
                AVStream* st = ctx->fmt->streams[ctx->video_idx];
                int64_t ms = ts_to_ms_norm(ctx, raw_pts, st->time_base, ctx->last_vpts_ms + ctx->frame_dur_ms);
                ctx->last_vpts_ms = ms;
                if (__atomic_load_n(&ctx->d3d11_zero_copy, __ATOMIC_SEQ_CST) != 0) {
                    AVFrame* wrapped = av_frame_alloc();
                    AVBufferRef* buf = wrapped
                        ? av_buffer_create((uint8_t*)cv, 1, apple_cv_buf_free, NULL, AV_BUFFER_FLAG_READONLY)
                        : NULL;
                    if (wrapped && buf) {
                        wrapped->format = AV_PIX_FMT_VIDEOTOOLBOX;
                        wrapped->width = (int)CVPixelBufferGetWidth(cv);
                        wrapped->height = (int)CVPixelBufferGetHeight(cv);
                        wrapped->data[3] = (uint8_t*)cv;
                        wrapped->buf[0] = buf;
                        wrapped->pts = raw_pts;
                        wrapped->best_effort_timestamp = raw_pts;
                        wrapped->colorspace = st->codecpar->color_space;
                        wrapped->color_range = st->codecpar->color_range;
                        wrapped->color_trc = st->codecpar->color_trc;
                        OSType pix = CVPixelBufferGetPixelFormatType(cv);
                        int bpc = (pix == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
                                   pix == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange) ? 10 : 8;
                        memset(out, 0, sizeof(*out));
                        out->kind = HOLO_FF_EVENT_VIDEO_IOSURFACE;
                        out->pts_ms = ms;
                        out->w = wrapped->width;
                        out->h = wrapped->height;
                        out->bpc = bpc;
                        out->color_space = classify_color_space(wrapped->colorspace, wrapped->width, wrapped->height);
                        out->color_trc = effective_color_trc(wrapped, st);
                        out->bt2020 = (out->color_space == HOLO_FF_CS_BT2020) ? 1 : 0;
                        out->full_range = (wrapped->color_range == AVCOL_RANGE_JPEG) ? 1 : 0;
                        out->hw_frame = (void*)wrapped;
                        ctx->hw_frames_decoded++;
                        return 0;
                    }
                    if (wrapped) av_frame_free(&wrapped);
                }
                if (apple_copy_cv_to_avframe(cv, ctx->hw_sw_frame) == 0) {
                    ctx->hw_sw_frame->pts = raw_pts;
                    ctx->hw_sw_frame->best_effort_timestamp = raw_pts;
                    ctx->hw_sw_frame->colorspace = st->codecpar->color_space;
                    ctx->hw_sw_frame->color_range = st->codecpar->color_range;
                    ctx->hw_sw_frame->color_trc = st->codecpar->color_trc;
                    CVPixelBufferRelease(cv);
                    ctx->hw_frames_decoded++;
                    emit_video_frame(ctx, ctx->hw_sw_frame, out);
                    return 0;
                }
                CVPixelBufferRelease(cv);
                int fb = try_fallback_sw_video(ctx, err, err_len);
                if (fb > 0) continue;
                int rec = try_recover_hw_video(ctx, err, err_len);
                if (rec > 0) continue;
            }
        }
#endif
        if (!v_paused && ctx->vdec && (!ctx->vdec_poll_skip || ctx->flushing_v)) {
            int r = avcodec_receive_frame(ctx->vdec, ctx->vframe);
            if (r == 0) {
#ifdef _WIN32
                if (ctx->vframe->format == AV_PIX_FMT_D3D11 &&
                    InterlockedCompareExchange(&ctx->d3d11_zero_copy, 0, 0) != 0) {
                    AVFrame* cloned = av_frame_clone(ctx->vframe);
                    if (cloned) {
                        AVStream* st = ctx->fmt->streams[ctx->video_idx];
                        int trc = effective_color_trc(cloned, st);
                        int64_t pts = (cloned->best_effort_timestamp != AV_NOPTS_VALUE) ? cloned->best_effort_timestamp : cloned->pts;
                        int64_t ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_vpts_ms + ctx->frame_dur_ms);
                        ctx->last_vpts_ms = ms;
                        int bpc = 8;
                        if (cloned->hw_frames_ctx) {
                            AVHWFramesContext* fc = (AVHWFramesContext*)cloned->hw_frames_ctx->data;
                            if (fc && fc->sw_format == AV_PIX_FMT_P010LE) bpc = 10;
                        }
                        memset(out, 0, sizeof(*out));
                        out->kind = HOLO_FF_EVENT_VIDEO_D3D11;
                        out->pts_ms = ms;
                        out->w = cloned->width;
                        out->h = cloned->height;
                        out->bpc = bpc;
                        out->color_space = classify_color_space(cloned->colorspace, cloned->width, cloned->height);
                        out->color_trc = trc;
                        out->bt2020 = (out->color_space == HOLO_FF_CS_BT2020) ? 1 : 0;
                        out->full_range = (cloned->color_range == AVCOL_RANGE_JPEG) ? 1 : 0;
                        out->hw_frame = (void*)cloned;
                        ctx->hw_frames_decoded++;
                        av_frame_unref(ctx->vframe);
                        return 0;
                    }
                }
#elif defined(__APPLE__)
                if (ctx->vframe->format == AV_PIX_FMT_VIDEOTOOLBOX &&
                    __atomic_load_n(&ctx->d3d11_zero_copy, __ATOMIC_SEQ_CST) != 0) {
                    AVFrame* cloned = av_frame_clone(ctx->vframe);
                    if (cloned) {
                        AVStream* st = ctx->fmt->streams[ctx->video_idx];
                        int64_t pts = (cloned->best_effort_timestamp != AV_NOPTS_VALUE) ? cloned->best_effort_timestamp : cloned->pts;
                        int64_t ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_vpts_ms + ctx->frame_dur_ms);
                        ctx->last_vpts_ms = ms;
                        int bpc = 8;
                        if (cloned->data[3]) {
                            OSType pix = CVPixelBufferGetPixelFormatType((CVPixelBufferRef)cloned->data[3]);
                            if (pix == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange ||
                                pix == kCVPixelFormatType_420YpCbCr10BiPlanarFullRange) {
                                bpc = 10;
                            }
                        }
                        memset(out, 0, sizeof(*out));
                        out->kind = HOLO_FF_EVENT_VIDEO_IOSURFACE;
                        out->pts_ms = ms;
                        out->w = cloned->width;
                        out->h = cloned->height;
                        out->bpc = bpc;
                        out->color_space = classify_color_space(cloned->colorspace, cloned->width, cloned->height);
                        out->color_trc = effective_color_trc(cloned, st);
                        out->bt2020 = (out->color_space == HOLO_FF_CS_BT2020) ? 1 : 0;
                        out->full_range = (cloned->color_range == AVCOL_RANGE_JPEG) ? 1 : 0;
                        out->hw_frame = (void*)cloned;
                        ctx->hw_frames_decoded++;
                        av_frame_unref(ctx->vframe);
                        return 0;
                    }
                }
#elif defined(__ANDROID__)
                if (ctx->vframe->format == AV_PIX_FMT_MEDIACODEC && ctx->vframe->data[3]) {
                    AVFrame* cloned = av_frame_clone(ctx->vframe);
                    if (cloned) {
                        AVStream* st = ctx->fmt->streams[ctx->video_idx];
                        int64_t pts = (cloned->best_effort_timestamp != AV_NOPTS_VALUE) ? cloned->best_effort_timestamp : cloned->pts;
                        int64_t ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_vpts_ms + ctx->frame_dur_ms);
                        ctx->last_vpts_ms = ms;
                        memset(out, 0, sizeof(*out));
                        out->kind = HOLO_FF_EVENT_VIDEO_MEDIACODEC;
                        out->pts_ms = ms;
                        out->w = cloned->width;
                        out->h = cloned->height;
                        out->bpc = codecpar_bpc(st->codecpar);
                        out->color_space = classify_color_space(cloned->colorspace, cloned->width, cloned->height);
                        out->color_trc = effective_color_trc(cloned, st);
                        out->bt2020 = (out->color_space == HOLO_FF_CS_BT2020) ? 1 : 0;
                        out->full_range = (cloned->color_range == AVCOL_RANGE_JPEG) ? 1 : 0;
                        out->hw_frame = (void*)cloned;
                        ctx->hw_frames_decoded++;
                        av_frame_unref(ctx->vframe);
                        return 0;
                    }
                }
#elif defined(__linux__) && !defined(__ANDROID__)
                if ((ctx->vframe->format == AV_PIX_FMT_VAAPI || ctx->vframe->format == AV_PIX_FMT_CUDA) &&
                    __atomic_load_n(&ctx->d3d11_zero_copy, __ATOMIC_SEQ_CST) != 0) {
                    AVFrame* cloned = av_frame_clone(ctx->vframe);
                    if (cloned) {
                        AVStream* st = ctx->fmt->streams[ctx->video_idx];
                        int64_t pts = (cloned->best_effort_timestamp != AV_NOPTS_VALUE) ? cloned->best_effort_timestamp : cloned->pts;
                        int64_t ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_vpts_ms + ctx->frame_dur_ms);
                        ctx->last_vpts_ms = ms;
                        int bpc = 8;
                        if (cloned->hw_frames_ctx) {
                            AVHWFramesContext* fc = (AVHWFramesContext*)cloned->hw_frames_ctx->data;
                            if (fc && fc->sw_format == AV_PIX_FMT_P010LE) bpc = 10;
                        }
                        memset(out, 0, sizeof(*out));
                        out->kind = (cloned->format == AV_PIX_FMT_CUDA) ? HOLO_FF_EVENT_VIDEO_CUDA : HOLO_FF_EVENT_VIDEO_DMABUF;
                        out->pts_ms = ms;
                        out->w = cloned->width;
                        out->h = cloned->height;
                        out->bpc = bpc;
                        out->color_space = classify_color_space(cloned->colorspace, cloned->width, cloned->height);
                        out->color_trc = effective_color_trc(cloned, st);
                        out->bt2020 = (out->color_space == HOLO_FF_CS_BT2020) ? 1 : 0;
                        out->full_range = (cloned->color_range == AVCOL_RANGE_JPEG) ? 1 : 0;
                        out->hw_frame = (void*)cloned;
                        ctx->hw_frames_decoded++;
                        av_frame_unref(ctx->vframe);
                        return 0;
                    }
                }
#endif
                AVFrame* ready = NULL;
                if (ensure_sw_frame(ctx, ctx->vframe, &ready) < 0) {
                    av_frame_unref(ctx->vframe);
                    av_frame_unref(ctx->hw_sw_frame);
                    int fb = try_fallback_sw_video(ctx, err, err_len);
                    if (fb > 0) continue;
                    int rec = try_recover_hw_video(ctx, err, err_len);
                    if (rec > 0) continue;
                    set_err(err, err_len, "pixel format conversion failed");
                    out->kind = HOLO_FF_EVENT_ERROR;
                    return -1;
                }
                ctx->hw_frames_decoded++;
                emit_video_frame(ctx, ready, out);
                return 0;
            } else if (r == AVERROR(EAGAIN)) {
                // Avoid re-blocking in MediaCodec's 8 ms OUTPUT_DEQUEUE_TIMEOUT_US until a new
                // video packet is submitted to `vdec`.
                ctx->vdec_poll_skip = 1;
            } else if (r != AVERROR_EOF) {
                av_frame_unref(ctx->vframe);
                int fb = try_fallback_sw_video(ctx, err, err_len);
                if (fb > 0) continue;
                int rec = try_recover_hw_video(ctx, err, err_len);
                if (rec > 0) continue;
                set_av_err(err, err_len, "video decode", r);
                out->kind = HOLO_FF_EVENT_ERROR;
                return -1;
            }
        }

        // 3. If EOF was reached and both decoders + buffered video packets finished draining, emit EOF.
        if (ctx->eof_input && ctx->vpkt_q_len == 0) {
            if (!v_paused && !ctx->flushing_v) {
#ifdef __APPLE__
                if (ctx->vt_av1.active) {
                    apple_vt_av1_drain_eof(ctx);
                }
#endif
                if (ctx->vdec) {
                    avcodec_send_packet(ctx->vdec, NULL);
                    ctx->vdec_poll_skip = 0;
                }
                ctx->flushing_v = 1;
                continue;
            }
            memset(out, 0, sizeof(*out));
            out->kind = HOLO_FF_EVENT_EOF;
            return 0;
        }

        // 4. Feed queued compressed video packets first once video output is unpaused,
        // else re-submit buffered EAGAIN packet, else read next packet from container.
        if (!v_paused && ctx->vpkt_q_len > 0 && !ctx->has_buffered_av_pkt) {
            AVPacket* qp = ctx->vpkt_q[ctx->vpkt_q_head];
            ctx->vpkt_q[ctx->vpkt_q_head] = NULL;
            ctx->vpkt_q_head = (ctx->vpkt_q_head + 1) % VPKT_Q_CAP;
            ctx->vpkt_q_len--;
            av_packet_move_ref(ctx->pkt, qp);
            av_packet_free(&qp);
        } else if (!ctx->has_buffered_av_pkt) {
            int r;
#ifdef _WIN32
            if (ctx->use_reader_thread && ctx->pkt_q_init) {
                r = read_next_packet_from_queue(ctx, ctx->pkt, err, err_len);
                if (r == -2 || r == -3) {
                    memset(out, 0, sizeof(*out));
                    out->kind = HOLO_FF_EVENT_ERROR;
                    return -1;
                }
            } else
#endif
            {
                r = av_read_frame(ctx->fmt, ctx->pkt);
            }
            if (r == AVERROR_EOF) {
                ctx->eof_input = 1;
                if (!v_paused && ctx->vpkt_q_len == 0 && !ctx->flushing_v) {
#ifdef __APPLE__
                    if (ctx->vt_av1.active) {
                        apple_vt_av1_drain_eof(ctx);
                    }
#endif
                    if (ctx->vdec) {
                        avcodec_send_packet(ctx->vdec, NULL);
                        ctx->vdec_poll_skip = 0;
                    }
                    ctx->flushing_v = 1;
                }
                if (ctx->adec && !ctx->flushing_a) {
                    avcodec_send_packet(ctx->adec, NULL);
                    ctx->flushing_a = 1;
                }
                continue;
            } else if (r < 0) {
                set_av_err(err, err_len, "read error", r);
                out->kind = HOLO_FF_EVENT_ERROR;
                return -1;
            }
        } else {
            av_packet_move_ref(ctx->pkt, ctx->pending_pkt);
            ctx->has_buffered_av_pkt = 0;
        }

        int sidx = ctx->pkt->stream_index;

        if (sidx == ctx->video_idx) {
            if (v_paused && ctx->vpkt_q_len < VPKT_Q_CAP) {
                AVPacket* qp = av_packet_alloc();
                if (qp) {
                    av_packet_move_ref(qp, ctx->pkt);
                    ctx->vpkt_q[ctx->vpkt_q_tail] = qp;
                    ctx->vpkt_q_tail = (ctx->vpkt_q_tail + 1) % VPKT_Q_CAP;
                    ctx->vpkt_q_len++;
                    continue;
                }
            }
#ifdef __APPLE__
            if (ctx->vt_av1.active) {
                int sr = apple_vt_av1_send(ctx, ctx->pkt);
                av_packet_unref(ctx->pkt);
                if (sr < 0) {
                    int fb = try_fallback_sw_video(ctx, err, err_len);
                    if (fb > 0) continue;
                    int rec = try_recover_hw_video(ctx, err, err_len);
                    if (rec > 0) continue;
                }
                continue;
            }
#endif
            if (ctx->video_is_av1) {
                if (copy_pkt_data(ctx, ctx->pkt->data, ctx->pkt->size) < 0) {
                    av_packet_unref(ctx->pkt);
                    set_err(err, err_len, "oom");
                    out->kind = HOLO_FF_EVENT_ERROR;
                    return -1;
                }
                AVStream* st = ctx->fmt->streams[ctx->video_idx];
                memset(out, 0, sizeof(*out));
                out->kind = HOLO_FF_EVENT_VIDEO_AV1;
                int64_t pts = (ctx->pkt->pts != AV_NOPTS_VALUE) ? ctx->pkt->pts : ctx->pkt->dts;
                int64_t ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_vpts_ms + ctx->frame_dur_ms);
                ctx->last_vpts_ms = ms;
                out->pts_ms = ms;
                out->color_trc = effective_color_trc(NULL, st);
                out->data = ctx->pkt_buf;
                out->data_len = ctx->pkt->size;
                av_packet_unref(ctx->pkt);
                return 0;
            } else if (ctx->vdec) {
                ctx->vdec_poll_skip = 0;
                int sr = avcodec_send_packet(ctx->vdec, ctx->pkt);
                if (sr == AVERROR(EAGAIN)) {
                    av_packet_move_ref(ctx->pending_pkt, ctx->pkt);
                    ctx->has_buffered_av_pkt = 1;
                } else if (sr < 0 && sr != AVERROR_EOF) {
                    av_packet_unref(ctx->pkt);
                    int fb = try_fallback_sw_video(ctx, err, err_len);
                    if (fb > 0) continue;
                    int rec = try_recover_hw_video(ctx, err, err_len);
                    if (rec > 0) continue;
                } else {
                    av_packet_unref(ctx->pkt);
                    if (sr < 0 && (try_fallback_sw_video(ctx, err, err_len) > 0 || try_recover_hw_video(ctx, err, err_len) > 0)) {
                        continue;
                    }
                }
                continue;
            }
        } else if (sidx == ctx->selected_audio_idx && ctx->adec) {
            int sr = avcodec_send_packet(ctx->adec, ctx->pkt);
            if (sr == AVERROR(EAGAIN)) {
                av_packet_move_ref(ctx->pending_pkt, ctx->pkt);
                ctx->has_buffered_av_pkt = 1;
            } else {
                av_packet_unref(ctx->pkt);
            }
            continue;
        } else {
            // Check subtitle streams (keep all sub tracks demuxed for instant switch).
            TrackSlot* sub = NULL;
            for (int i = 0; i < ctx->num_sub; i++) {
                if (ctx->sub_tracks[i].stream_idx == sidx) {
                    sub = &ctx->sub_tracks[i];
                    break;
                }
            }
            if (sub && ctx->pkt->data && ctx->pkt->size > 0) {
                AVStream* st = ctx->fmt->streams[sidx];
                int64_t pts = (ctx->pkt->pts != AV_NOPTS_VALUE) ? ctx->pkt->pts : ctx->pkt->dts;
                int64_t pts_ms = ts_to_ms_norm(ctx, pts, st->time_base, ctx->last_vpts_ms);
                int64_t dur_ms = (ctx->pkt->duration > 0) ? ts_to_ms(ctx->pkt->duration, st->time_base) : 0;

                if (sub->is_bitmap) {
                    if (!sub->sdec) {
                        char serr[256];
                        if (open_decoder_for_stream(ctx->fmt, sidx, &sub->sdec, serr, sizeof(serr)) < 0) {
                            av_packet_unref(ctx->pkt);
                            continue;
                        }
                    }
                    AVSubtitle avsub;
                    memset(&avsub, 0, sizeof(avsub));
                    int got_sub = 0;
                    int dr = avcodec_decode_subtitle2(sub->sdec, &avsub, &got_sub, ctx->pkt);
                    av_packet_unref(ctx->pkt);
                    if (dr < 0 || !got_sub) {
                        avsubtitle_free(&avsub);
                        continue;
                    }
                    int64_t show_ms = pts_ms + (int64_t)avsub.start_display_time;
                    int64_t sub_dur = (avsub.end_display_time > avsub.start_display_time)
                        ? (int64_t)(avsub.end_display_time - avsub.start_display_time)
                        : (dur_ms > 0 ? dur_ms : 5000);
                    int canvas_w = (sub->sdec->width > 0) ? sub->sdec->width :
                                   (ctx->video_idx >= 0 ? ctx->fmt->streams[ctx->video_idx]->codecpar->width : 1920);
                    int canvas_h = (sub->sdec->height > 0) ? sub->sdec->height :
                                   (ctx->video_idx >= 0 ? ctx->fmt->streams[ctx->video_idx]->codecpar->height : 1080);

                    int min_x = canvas_w, min_y = canvas_h, max_x = 0, max_y = 0, has_bm = 0;
                    for (unsigned ri = 0; ri < avsub.num_rects; ri++) {
                        AVSubtitleRect* r = avsub.rects[ri];
                        if (!r || r->type != SUBTITLE_BITMAP || r->w <= 0 || r->h <= 0 || !r->data[0] || !r->data[1]) continue;
                        if (r->x < min_x) min_x = r->x;
                        if (r->y < min_y) min_y = r->y;
                        if (r->x + r->w > max_x) max_x = r->x + r->w;
                        if (r->y + r->h > max_y) max_y = r->y + r->h;
                        has_bm = 1;
                    }
                    memset(out, 0, sizeof(*out));
                    out->kind = HOLO_FF_EVENT_SUB_BITMAP;
                    out->track_id = sub->id;
                    out->pts_ms = show_ms;
                    out->dur_ms = sub_dur;
                    out->sub_canvas_w = canvas_w;
                    out->sub_canvas_h = canvas_h;
                    if (!has_bm || max_x <= min_x || max_y <= min_y) {
                        avsubtitle_free(&avsub);
                        return 0;
                    }
                    if (min_x < 0) min_x = 0;
                    if (min_y < 0) min_y = 0;
                    int bw = max_x - min_x;
                    int bh = max_y - min_y;
                    int need = bw * bh * 4;
                    if (need > ctx->sub_rgba_cap) {
                        uint8_t* nb = (uint8_t*)realloc(ctx->sub_rgba_buf, (size_t)need);
                        if (!nb) {
                            avsubtitle_free(&avsub);
                            continue;
                        }
                        ctx->sub_rgba_buf = nb;
                        ctx->sub_rgba_cap = need;
                    }
                    memset(ctx->sub_rgba_buf, 0, (size_t)need);
                    for (unsigned ri = 0; ri < avsub.num_rects; ri++) {
                        AVSubtitleRect* r = avsub.rects[ri];
                        if (!r || r->type != SUBTITLE_BITMAP || r->w <= 0 || r->h <= 0 || !r->data[0] || !r->data[1]) continue;
                        const uint32_t* pal = (const uint32_t*)r->data[1];
                        for (int y = 0; y < r->h; y++) {
                            int dy = r->y + y - min_y;
                            if (dy < 0 || dy >= bh) continue;
                            const uint8_t* srow = r->data[0] + y * r->linesize[0];
                            uint8_t* drow = ctx->sub_rgba_buf + (dy * bw) * 4;
                            for (int x = 0; x < r->w; x++) {
                                int dx = r->x + x - min_x;
                                if (dx < 0 || dx >= bw) continue;
                                uint32_t argb = pal[srow[x]];
                                uint32_t a = (argb >> 24) & 0xFF;
                                if (a == 0) continue;
                                uint32_t cr = (argb >> 16) & 0xFF;
                                uint32_t cg = (argb >> 8) & 0xFF;
                                uint32_t cb = argb & 0xFF;
                                uint8_t* p = drow + dx * 4;
                                p[0] = (uint8_t)((cr * a + 127) / 255);
                                p[1] = (uint8_t)((cg * a + 127) / 255);
                                p[2] = (uint8_t)((cb * a + 127) / 255);
                                p[3] = (uint8_t)a;
                            }
                        }
                    }
                    out->w = bw;
                    out->h = bh;
                    out->sub_x = min_x;
                    out->sub_y = min_y;
                    out->data = ctx->sub_rgba_buf;
                    out->data_len = need;
                    avsubtitle_free(&avsub);
                    return 0;
                }

                const uint8_t* ptr = ctx->pkt->data;
                int len = ctx->pkt->size;
                if (st->codecpar->codec_id == AV_CODEC_ID_MOV_TEXT && len >= 2) {
                    int tlen = ((int)ptr[0] << 8) | (int)ptr[1];
                    if (tlen <= len - 2) {
                        ptr += 2;
                        len = tlen;
                    }
                }
                if (copy_pkt_data(ctx, ptr, len) < 0) {
                    av_packet_unref(ctx->pkt);
                    set_err(err, err_len, "oom");
                    out->kind = HOLO_FF_EVENT_ERROR;
                    return -1;
                }
                memset(out, 0, sizeof(*out));
                out->kind = HOLO_FF_EVENT_SUB_PKT;
                out->track_id = sub->id;
                out->is_ass = sub->is_ass;
                out->pts_ms = pts_ms;
                out->dur_ms = (dur_ms > 0) ? dur_ms : (sub->is_ass ? 0 : 3000);
                out->data = ctx->pkt_buf;
                out->data_len = len;
                av_packet_unref(ctx->pkt);
                return 0;
            }
        }

        av_packet_unref(ctx->pkt);
    }
}

/* ---- Lossless stream-copy video clipper (mp4 / matroska) ---- */

static int clip_interrupt_cb(void* opaque) {
    volatile int32_t* flag = (volatile int32_t*)opaque;
    return (flag && *flag != 0) ? 1 : 0;
}

static int clip_open_input(AVFormatContext** out_fmt, const char* url,
                           const char* headers_crlf, const char* user_agent, const char* referer,
                           volatile int32_t* abort_flag, char* err, int err_len) {
    AVFormatContext* fmt = avformat_alloc_context();
    if (!fmt) {
        set_err(err, err_len, "avformat_alloc_context failed");
        return -1;
    }
    fmt->interrupt_callback.callback = clip_interrupt_cb;
    fmt->interrupt_callback.opaque = (void*)abort_flag;

    AVDictionary* opts = NULL;
    build_open_opts(&opts, url, user_agent, referer, headers_crlf);
    int r = avformat_open_input(&fmt, url, NULL, &opts);
    av_dict_free(&opts);
    if (r == AVERROR_INVALIDDATA && is_http_url(url)) {
        const AVInputFormat* hls_fmt = av_find_input_format("hls");
        if (hls_fmt) {
            if (fmt) avformat_close_input(&fmt);
            fmt = avformat_alloc_context();
            if (fmt) {
                fmt->interrupt_callback.callback = clip_interrupt_cb;
                fmt->interrupt_callback.opaque = (void*)abort_flag;
                AVDictionary* hopts = NULL;
                build_open_opts(&hopts, url, user_agent, referer, headers_crlf);
                r = avformat_open_input(&fmt, url, hls_fmt, &hopts);
                av_dict_free(&hopts);
            }
        }
    }
    if (r < 0) {
        if (fmt) avformat_close_input(&fmt);
        set_av_err(err, err_len, "open clip source", r);
        return -1;
    }
    if (is_http_url(url)) {
        fmt->probesize = 512 * 1024;
        fmt->max_analyze_duration = 1500000;
    }
    r = avformat_find_stream_info(fmt, NULL);
    if (r < 0) {
        avformat_close_input(&fmt);
        set_av_err(err, err_len, "probe clip source", r);
        return -1;
    }
    *out_fmt = fmt;
    return 0;
}

static int64_t clip_pkt_us(const AVPacket* pkt, AVRational tb, int64_t start_us) {
    int64_t ts = (pkt->pts != AV_NOPTS_VALUE) ? pkt->pts : pkt->dts;
    if (ts == AV_NOPTS_VALUE) return AV_NOPTS_VALUE;
    int64_t us = av_rescale_q(ts, tb, (AVRational){1, 1000000});
    if (start_us != AV_NOPTS_VALUE) us -= start_us;
    return us;
}

static int clip_write_rebased(AVFormatContext* out_fmt, int out_idx, AVStream* in_st,
                              AVPacket* pkt, AVBSFContext* bsf, int64_t in_start_us,
                              int64_t base_us, int64_t* last_dts, char* err, int err_len) {
    AVStream* out_st = out_fmt->streams[out_idx];
    AVRational us_tb = (AVRational){1, 1000000};

    int64_t pts_us = (pkt->pts != AV_NOPTS_VALUE)
        ? av_rescale_q(pkt->pts, in_st->time_base, us_tb) - (in_start_us != AV_NOPTS_VALUE ? in_start_us : 0)
        : AV_NOPTS_VALUE;
    int64_t dts_us = (pkt->dts != AV_NOPTS_VALUE)
        ? av_rescale_q(pkt->dts, in_st->time_base, us_tb) - (in_start_us != AV_NOPTS_VALUE ? in_start_us : 0)
        : pts_us;
    if (pts_us == AV_NOPTS_VALUE) pts_us = dts_us;
    if (dts_us == AV_NOPTS_VALUE) {
        dts_us = base_us;
        pts_us = base_us;
    }
    int64_t rel_pts_us = pts_us - base_us;
    int64_t rel_dts_us = dts_us - base_us;
    if (rel_dts_us < 0) rel_dts_us = 0;
    if (rel_pts_us < rel_dts_us) rel_pts_us = rel_dts_us;

    pkt->pts = av_rescale_q(rel_pts_us, us_tb, out_st->time_base);
    pkt->dts = av_rescale_q(rel_dts_us, us_tb, out_st->time_base);
    if (pkt->duration > 0) {
        pkt->duration = av_rescale_q(pkt->duration, in_st->time_base, out_st->time_base);
    }
    if (*last_dts != AV_NOPTS_VALUE && pkt->dts <= *last_dts) {
        pkt->dts = *last_dts + 1;
    }
    if (pkt->pts < pkt->dts) {
        pkt->pts = pkt->dts;
    }
    *last_dts = pkt->dts;
    pkt->stream_index = out_idx;
    pkt->pos = -1;

    if (bsf) {
        int r = av_bsf_send_packet(bsf, pkt);
        if (r < 0) {
            set_av_err(err, err_len, "aac bsf send", r);
            return -1;
        }
        while (1) {
            AVPacket* fp = av_packet_alloc();
            if (!fp) return -1;
            r = av_bsf_receive_packet(bsf, fp);
            if (r == AVERROR(EAGAIN) || r == AVERROR_EOF) {
                av_packet_free(&fp);
                break;
            }
            if (r < 0) {
                av_packet_free(&fp);
                set_av_err(err, err_len, "aac bsf recv", r);
                return -1;
            }
            fp->stream_index = out_idx;
            int wr = av_interleaved_write_frame(out_fmt, fp);
            av_packet_free(&fp);
            if (wr < 0) {
                set_av_err(err, err_len, "write clip packet", wr);
                return -1;
            }
        }
        return 0;
    }

    int wr = av_interleaved_write_frame(out_fmt, pkt);
    if (wr < 0) {
        set_av_err(err, err_len, "write clip packet", wr);
        return -1;
    }
    return 0;
}

HOLO_FF_API int holo_ff_clip_export(const char* url,
                                    const char* audio_url,
                                    const char* headers_crlf,
                                    const char* user_agent,
                                    const char* referer,
                                    int64_t start_ms,
                                    int64_t end_ms,
                                    const char* out_path,
                                    volatile int32_t* abort_flag,
                                    char* err,
                                    int err_len) {
    if (!url || !*url || !out_path || !*out_path) {
        set_err(err, err_len, "invalid clip arguments");
        return -1;
    }
    if (start_ms < 0) start_ms = 0;
    if (end_ms <= start_ms + 100) {
        set_err(err, err_len, "clip is too short");
        return -1;
    }

    ensure_av_log_cb();
    clear_last_ff_err();
    avformat_network_init();

    AVFormatContext* in_v = NULL;
    AVFormatContext* in_a = NULL;
    AVFormatContext* out_fmt = NULL;
    AVBSFContext* aac_bsf = NULL;
    AVPacket* pkt = av_packet_alloc();
    int rc = -1;
    int wrote_header = 0;

    if (!pkt) {
        set_err(err, err_len, "out of memory");
        goto cleanup;
    }

    if (clip_open_input(&in_v, url, headers_crlf, user_agent, referer, abort_flag, err, err_len) < 0) {
        goto cleanup;
    }
    int v_in_idx = av_find_best_stream(in_v, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
    if (v_in_idx >= 0 && (in_v->streams[v_in_idx]->disposition & AV_DISPOSITION_ATTACHED_PIC)) {
        v_in_idx = -1;
        for (unsigned i = 0; i < in_v->nb_streams; i++) {
            AVStream* cand = in_v->streams[i];
            if (cand->codecpar->codec_type == AVMEDIA_TYPE_VIDEO &&
                !(cand->disposition & AV_DISPOSITION_ATTACHED_PIC)) {
                v_in_idx = (int)i;
                break;
            }
        }
    }
    if (v_in_idx < 0) {
        set_err(err, err_len, "no video stream found");
        goto cleanup;
    }

    int a_in_idx = -1;
    int separate_audio = (audio_url && *audio_url);
    if (separate_audio) {
        if (clip_open_input(&in_a, audio_url, headers_crlf, user_agent, referer, abort_flag, err, err_len) == 0) {
            a_in_idx = av_find_best_stream(in_a, AVMEDIA_TYPE_AUDIO, -1, -1, NULL, 0);
            if (a_in_idx < 0) {
                avformat_close_input(&in_a);
                separate_audio = 0;
            }
        } else {
            separate_audio = 0;
        }
    }
    if (!separate_audio) {
        a_in_idx = av_find_best_stream(in_v, AVMEDIA_TYPE_AUDIO, -1, v_in_idx, NULL, 0);
    }

    size_t plen = strlen(out_path);
    int is_mkv = (plen >= 4 &&
                  (out_path[plen - 4] == '.') &&
                  (out_path[plen - 3] == 'm' || out_path[plen - 3] == 'M') &&
                  (out_path[plen - 2] == 'k' || out_path[plen - 2] == 'K') &&
                  (out_path[plen - 1] == 'v' || out_path[plen - 1] == 'V'));
    const char* fmt_name = is_mkv ? "matroska" : "mp4";

    int r = avformat_alloc_output_context2(&out_fmt, NULL, fmt_name, out_path);
    if (r < 0 || !out_fmt) {
        set_av_err(err, err_len, "create clip muxer", r < 0 ? r : AVERROR_MUXER_NOT_FOUND);
        goto cleanup;
    }

    AVStream* in_vst = in_v->streams[v_in_idx];
    AVStream* out_vst = avformat_new_stream(out_fmt, NULL);
    if (!out_vst) {
        set_err(err, err_len, "new video stream failed");
        goto cleanup;
    }
    if (avcodec_parameters_copy(out_vst->codecpar, in_vst->codecpar) < 0) {
        set_err(err, err_len, "copy video codecpar failed");
        goto cleanup;
    }
    out_vst->codecpar->codec_tag = 0;
    out_vst->time_base = in_vst->time_base;
    int v_out_idx = out_vst->index;

    int a_out_idx = -1;
    AVStream* in_ast = NULL;
    if (a_in_idx >= 0) {
        AVFormatContext* a_src = separate_audio ? in_a : in_v;
        in_ast = a_src->streams[a_in_idx];
        AVStream* out_ast = avformat_new_stream(out_fmt, NULL);
        if (!out_ast) {
            set_err(err, err_len, "new audio stream failed");
            goto cleanup;
        }
        if (avcodec_parameters_copy(out_ast->codecpar, in_ast->codecpar) < 0) {
            set_err(err, err_len, "copy audio codecpar failed");
            goto cleanup;
        }
        out_ast->codecpar->codec_tag = 0;
        out_ast->time_base = in_ast->time_base;
        a_out_idx = out_ast->index;

        /* MPEG-TS / HLS AAC streams often carry ADTS headers without extradata; MP4 requires ASC. */
        if (!is_mkv && in_ast->codecpar->codec_id == AV_CODEC_ID_AAC && in_ast->codecpar->extradata_size == 0) {
            const AVBitStreamFilter* f = av_bsf_get_by_name("aac_adtstoasc");
            if (f && av_bsf_alloc(f, &aac_bsf) == 0) {
                if (avcodec_parameters_copy(aac_bsf->par_in, in_ast->codecpar) == 0 &&
                    av_bsf_init(aac_bsf) == 0) {
                    avcodec_parameters_copy(out_ast->codecpar, aac_bsf->par_out);
                    out_ast->codecpar->codec_tag = 0;
                } else {
                    av_bsf_free(&aac_bsf);
                }
            }
        }
    }

    if (!(out_fmt->oformat->flags & AVFMT_NOFILE)) {
        r = avio_open(&out_fmt->pb, out_path, AVIO_FLAG_WRITE);
        if (r < 0) {
            set_av_err(err, err_len, "open output clip file", r);
            goto cleanup;
        }
    }

    AVDictionary* mux_opts = NULL;
    if (!is_mkv) {
        av_dict_set(&mux_opts, "movflags", "+faststart", 0);
    }
    r = avformat_write_header(out_fmt, &mux_opts);
    av_dict_free(&mux_opts);
    if (r < 0) {
        set_av_err(err, err_len, "write clip header", r);
        goto cleanup;
    }
    wrote_header = 1;

    int64_t v_start_us = (in_v->start_time != AV_NOPTS_VALUE && in_v->start_time > 0) ? in_v->start_time : 0;
    int64_t a_start_us = (separate_audio && in_a && in_a->start_time != AV_NOPTS_VALUE && in_a->start_time > 0) ? in_a->start_time : v_start_us;
    int64_t target_start_us = start_ms * 1000LL;
    int64_t target_end_us = end_ms * 1000LL;

    int got_v_key = 0;
    int64_t base_us = AV_NOPTS_VALUE;
    int64_t last_v_dts = AV_NOPTS_VALUE;
    int64_t last_a_dts = AV_NOPTS_VALUE;
    int64_t v_pkts_written = 0;

    for (int pass = 0; pass < 2 && v_pkts_written == 0; pass++) {
        int64_t key_lookback_us = (pass == 0) ? 15000000LL : 60000000LL;
        int64_t seek_target_us = (pass == 0)
            ? target_start_us
            : (target_start_us > 15000000LL ? target_start_us - 15000000LL : 0);
        if (seek_target_us > 0 || pass > 0) {
            av_seek_frame(in_v, -1, v_start_us + seek_target_us, AVSEEK_FLAG_BACKWARD);
            if (separate_audio && in_a) {
                av_seek_frame(in_a, -1, a_start_us + seek_target_us, AVSEEK_FLAG_BACKWARD);
            }
        }

        while (1) {
            if (abort_flag && *abort_flag) {
                set_err(err, err_len, "clip cancelled");
                goto cleanup;
            }
            r = av_read_frame(in_v, pkt);
            if (r == AVERROR_EOF) break;
            if (r < 0) {
                if (v_pkts_written > 0) break;
                set_av_err(err, err_len, "read clip packet", r);
                goto cleanup;
            }

            if (pkt->stream_index == v_in_idx) {
                int64_t us = clip_pkt_us(pkt, in_vst->time_base, v_start_us);
                if (!got_v_key) {
                    /* Wait for a keyframe close to target_start_us (covers 10-15s anime GOPs on pass 0,
                     * and up to 60s still-frame GOPs on pass 1). */
                    if (!(pkt->flags & AV_PKT_FLAG_KEY)) {
                        av_packet_unref(pkt);
                        continue;
                    }
                    if (us != AV_NOPTS_VALUE && us < target_start_us - key_lookback_us) {
                        av_packet_unref(pkt);
                        continue;
                    }
                    if (us != AV_NOPTS_VALUE && us > target_end_us) {
                        av_packet_unref(pkt);
                        break;
                    }
                    got_v_key = 1;
                    int64_t dts_us = (pkt->dts != AV_NOPTS_VALUE)
                        ? av_rescale_q(pkt->dts, in_vst->time_base, (AVRational){1, 1000000}) - v_start_us
                        : us;
                    base_us = (us != AV_NOPTS_VALUE) ? ((dts_us != AV_NOPTS_VALUE && dts_us < us) ? dts_us : us) : target_start_us;
                }
                if (us != AV_NOPTS_VALUE && us > target_end_us) {
                    av_packet_unref(pkt);
                    break;
                }
                if (clip_write_rebased(out_fmt, v_out_idx, in_vst, pkt, NULL, v_start_us, base_us, &last_v_dts, err, err_len) < 0) {
                    av_packet_unref(pkt);
                    goto cleanup;
                }
                v_pkts_written++;
            } else if (!separate_audio && a_out_idx >= 0 && pkt->stream_index == a_in_idx) {
                if (got_v_key) {
                    int64_t us = clip_pkt_us(pkt, in_ast->time_base, v_start_us);
                    if (us == AV_NOPTS_VALUE || (us >= base_us - 40000LL && us <= target_end_us + 50000LL)) {
                        if (clip_write_rebased(out_fmt, a_out_idx, in_ast, pkt, aac_bsf, v_start_us, base_us, &last_a_dts, err, err_len) < 0) {
                            av_packet_unref(pkt);
                            goto cleanup;
                        }
                    }
                }
            }
            av_packet_unref(pkt);
        }
    }

    if (separate_audio && in_a && a_out_idx >= 0 && got_v_key) {
        while (1) {
            if (abort_flag && *abort_flag) {
                set_err(err, err_len, "clip cancelled");
                goto cleanup;
            }
            r = av_read_frame(in_a, pkt);
            if (r == AVERROR_EOF || r < 0) break;
            if (pkt->stream_index == a_in_idx) {
                int64_t us = clip_pkt_us(pkt, in_ast->time_base, a_start_us);
                if (us != AV_NOPTS_VALUE && us > target_end_us + 50000LL) {
                    av_packet_unref(pkt);
                    break;
                }
                if (us == AV_NOPTS_VALUE || us >= base_us - 40000LL) {
                    if (clip_write_rebased(out_fmt, a_out_idx, in_ast, pkt, aac_bsf, a_start_us, base_us, &last_a_dts, err, err_len) < 0) {
                        av_packet_unref(pkt);
                        goto cleanup;
                    }
                }
            }
            av_packet_unref(pkt);
        }
    }

    if (v_pkts_written == 0) {
        set_err(err, err_len, "no video frames captured in clip range");
        goto cleanup;
    }

    r = av_write_trailer(out_fmt);
    if (r < 0) {
        set_av_err(err, err_len, "finalize clip", r);
        goto cleanup;
    }
    rc = 0;

cleanup:
    if (pkt) av_packet_free(&pkt);
    if (aac_bsf) av_bsf_free(&aac_bsf);
    if (out_fmt) {
        if (!(out_fmt->oformat->flags & AVFMT_NOFILE) && out_fmt->pb) {
            avio_closep(&out_fmt->pb);
        }
        avformat_free_context(out_fmt);
    }
    if (in_a) avformat_close_input(&in_a);
    if (in_v) avformat_close_input(&in_v);
    if (rc != 0 && wrote_header && out_path) {
        remove(out_path);
    }
    return rc;
}
