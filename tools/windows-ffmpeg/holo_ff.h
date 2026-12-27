#ifndef HOLO_FF_H
#define HOLO_FF_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#ifdef _WIN32
#define HOLO_FF_API __declspec(dllexport)
#else
#define HOLO_FF_API __attribute__((visibility("default")))
#endif

#define HOLO_FF_EVENT_ERROR     -1
#define HOLO_FF_EVENT_VIDEO_YUV  1
#define HOLO_FF_EVENT_VIDEO_AV1  2
#define HOLO_FF_EVENT_AUDIO_PCM  3
#define HOLO_FF_EVENT_SUB_PKT    4
#define HOLO_FF_EVENT_EOF        5
#define HOLO_FF_EVENT_VIDEO_D3D11     6
#define HOLO_FF_EVENT_SUB_BITMAP      7
#define HOLO_FF_EVENT_VIDEO_DMABUF    8
#define HOLO_FF_EVENT_VIDEO_IOSURFACE 9
#define HOLO_FF_EVENT_VIDEO_CUDA      10
#define HOLO_FF_EVENT_VIDEO_MEDIACODEC 11

#define HOLO_FF_TRACK_AUDIO 0
#define HOLO_FF_TRACK_SUB   1

#define HOLO_FF_PIX_PLANAR     0
#define HOLO_FF_PIX_SEMIPLANAR 1

#define HOLO_FF_CS_BT709  0
#define HOLO_FF_CS_BT601  1
#define HOLO_FF_CS_BT2020 2

#define HOLO_FF_TRC_SDR 0
#define HOLO_FF_TRC_PQ  1
#define HOLO_FF_TRC_HLG 2

typedef struct HoloFf HoloFf;
typedef struct HoloD3D11Blitter HoloD3D11Blitter;
typedef struct HoloCudaBridge HoloCudaBridge;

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
    int32_t rotation_deg;
    int32_t sar_num;
    int32_t sar_den;
    char video_codec[32];
} HoloFfInfo;

typedef struct {
    int32_t id;
    int32_t is_default;
    int32_t is_ass;
    int32_t is_bitmap;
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
    int32_t color_space;
    int32_t color_trc;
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
    int32_t sub_x;
    int32_t sub_y;
    int32_t sub_canvas_w;
    int32_t sub_canvas_h;
    int32_t pad1;
    void* hw_frame;
} HoloFfEvent;

HOLO_FF_API const char* holo_ff_version(void);
HOLO_FF_API HoloFf* holo_ff_open(const char* url, const char* headers_crlf, const char* user_agent,
                                 const char* referer, int64_t start_ms, int audio_only,
                                 char* err, int err_len);
HOLO_FF_API HoloFf* holo_ff_open_with_surface(const char* url, const char* headers_crlf, const char* user_agent,
                                              const char* referer, int64_t start_ms, int audio_only,
                                              void* android_surface, char* err, int err_len);
HOLO_FF_API void holo_ff_abort(HoloFf* ctx);
HOLO_FF_API void holo_ff_close(HoloFf* ctx);
HOLO_FF_API int holo_ff_info(HoloFf* ctx, HoloFfInfo* out);
HOLO_FF_API int holo_ff_track(HoloFf* ctx, int kind, int idx, HoloFfTrack* out);
HOLO_FF_API int holo_ff_attachment(HoloFf* ctx, int idx, const char** name, const uint8_t** data, int* len);
HOLO_FF_API int holo_ff_select_audio(HoloFf* ctx, int audio_id);
HOLO_FF_API int holo_ff_select_sub(HoloFf* ctx, int sub_id);
HOLO_FF_API int holo_ff_seek(HoloFf* ctx, int64_t target_ms);
HOLO_FF_API int holo_ff_read(HoloFf* ctx, HoloFfEvent* out, char* err, int err_len);

typedef struct {
    void* iosurface;
    int32_t w;
    int32_t h;
    int32_t surf_w;
    int32_t surf_h;
    int32_t uv_w;
    int32_t uv_h;
    int32_t bpc;
} HoloVtSurface;

typedef struct {
    int32_t fd[2];
    uint64_t modifier[2];
    uint64_t stride[2];
    uint64_t offset[2];
    int32_t w;
    int32_t h;
    int32_t surf_w;
    int32_t surf_h;
    int32_t bpc;
} HoloDmaBuf;

HOLO_FF_API void holo_ff_set_d3d11_zero_copy(HoloFf* ctx, int enable);
HOLO_FF_API void holo_ff_set_video_paused(HoloFf* ctx, int paused);
HOLO_FF_API void holo_ff_hw_frame_unref(void* hw_frame);
HOLO_FF_API int holo_ff_hw_frame_copy_yuv(void* hw_frame, HoloFfEvent* out, void** out_sw_frame);
HOLO_FF_API int holo_ff_vt_export_iosurface(void* hw_frame, HoloVtSurface* out);
HOLO_FF_API void* holo_ff_vt_get_pixel_buffer(void* hw_frame);
HOLO_FF_API int holo_ff_mediacodec_render(void* hw_frame, int64_t render_time_ns);
HOLO_FF_API int holo_ff_vaapi_export_dmabuf(void* hw_frame, HoloDmaBuf* out);
HOLO_FF_API HoloD3D11Blitter* holo_ff_d3d11_blitter_create(void);
HOLO_FF_API void holo_ff_d3d11_blitter_destroy(HoloD3D11Blitter* b);
HOLO_FF_API int holo_ff_d3d11_blitter_blit(HoloD3D11Blitter* b, void* hw_frame,
                                           int bt2020, int full_range,
                                           void** out_device, void** out_tex,
                                           int* out_w, int* out_h);
HOLO_FF_API int holo_ff_d3d11_blitter_blit_ex(HoloD3D11Blitter* b, void* hw_frame,
                                              int color_space, int color_trc, int full_range,
                                              void** out_device, void** out_tex,
                                              int* out_w, int* out_h);
HOLO_FF_API void* holo_ff_d3d11_blitter_shared_handle(HoloD3D11Blitter* b);
HOLO_FF_API uint64_t holo_ff_d3d11_blitter_shared_handle_gen(HoloD3D11Blitter* b);

HOLO_FF_API HoloCudaBridge* holo_ff_cuda_bridge_create(void);
HOLO_FF_API void holo_ff_cuda_bridge_destroy(HoloCudaBridge* b);
HOLO_FF_API int holo_ff_cuda_bridge_copy(HoloCudaBridge* b, void* hw_frame,
                                         int vk_opaque_fd, uint64_t vk_mem_size, uint64_t vk_gen,
                                         uint32_t y_pitch, uint64_t uv_offset, uint32_t uv_pitch);
HOLO_FF_API int holo_ff_set_java_vm(void* vm);

/* Losslessly stream-copies [start_ms..end_ms] from url (+ optional separate audio_url)
 * into out_path (.mp4 or .mkv). Returns 0 on success, <0 on error. */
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
                                    int err_len);

#ifdef __cplusplus
}
#endif

#endif
