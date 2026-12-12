#ifndef HOLO_FF_H
#define HOLO_FF_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifdef _WIN32
#define HOLO_FF_API __declspec(dllexport)
#else
#define HOLO_FF_API
#endif

#define HOLO_FF_EVENT_ERROR     -1
#define HOLO_FF_EVENT_VIDEO_YUV  1
#define HOLO_FF_EVENT_VIDEO_AV1  2
#define HOLO_FF_EVENT_AUDIO_PCM  3
#define HOLO_FF_EVENT_SUB_PKT    4
#define HOLO_FF_EVENT_EOF        5

#define HOLO_FF_TRACK_AUDIO 0
#define HOLO_FF_TRACK_SUB   1

#define HOLO_FF_PIX_PLANAR     0
#define HOLO_FF_PIX_SEMIPLANAR 1

typedef struct HoloFf HoloFf;

typedef struct {
    int64_t dur_ms;
    int32_t w;
    int32_t h;
    double fps;
    int32_t video_is_av1;
    int32_t num_audio;
    int32_t num_sub;
    int32_t num_attachments;
    int32_t selected_audio_id;
    int32_t selected_sub_id;
    int32_t hwaccel;
    int32_t pad0;
    char video_codec[32];
} HoloFfInfo;

typedef struct {
    int32_t id;
    int32_t is_default;
    int32_t is_ass;
    int32_t extradata_len;
    const uint8_t* extradata;
    char lang[16];
    char title[128];
    char codec[32];
} HoloFfTrack;

typedef struct {
    int32_t kind;
    int32_t track_id;
    int64_t pts_ms;
    int64_t dur_ms;
    int32_t w;
    int32_t h;
    int32_t uv_w;
    int32_t uv_h;
    int32_t bpc;
    int32_t bt2020;
    int32_t full_range;
    int32_t y_stride_px;
    int32_t uv_stride_px;
    int32_t pixel_fmt;
    const uint8_t* y;
    const uint8_t* u;
    const uint8_t* v;
    const uint8_t* data;
    int32_t data_len;
    int32_t audio_frames;
    int32_t is_ass;
    int32_t pad1;
} HoloFfEvent;

HOLO_FF_API const char* holo_ff_version(void);
HOLO_FF_API HoloFf* holo_ff_open(const char* url, const char* headers_crlf, const char* user_agent,
                                 const char* referer, int64_t start_ms, int audio_only,
                                 char* err, int err_len);
HOLO_FF_API void holo_ff_abort(HoloFf* ctx);
HOLO_FF_API void holo_ff_close(HoloFf* ctx);
HOLO_FF_API int holo_ff_info(HoloFf* ctx, HoloFfInfo* out);
HOLO_FF_API int holo_ff_track(HoloFf* ctx, int kind, int idx, HoloFfTrack* out);
HOLO_FF_API int holo_ff_attachment(HoloFf* ctx, int idx, const char** name, const uint8_t** data, int* len);
HOLO_FF_API int holo_ff_select_audio(HoloFf* ctx, int audio_id);
HOLO_FF_API int holo_ff_select_sub(HoloFf* ctx, int sub_id);
HOLO_FF_API int holo_ff_seek(HoloFf* ctx, int64_t target_ms);
HOLO_FF_API int holo_ff_read(HoloFf* ctx, HoloFfEvent* out, char* err, int err_len);

#ifdef __cplusplus
}
#endif

#endif
