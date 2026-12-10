// Shared by video.m (AVPlayer) and mpvplay.m (the fallback player): what the app is told about a video.
#include <stddef.h>
#include <stdint.h>

typedef struct {
    int playing;    // asked to play (not paused by the person)
    int buffering;  // waiting for data
    int64_t pos_ms;
    int64_t dur_ms; // 0 until known
    int w, h;       // 0 until known
    int ended;
    int failed;
    int sound;      // 0 not known yet, 1 a sound track is there, 2 none
    char err[320];
} HvState;

// The fallback player (mpvplay.m). hm_is: 1 when `h` was made by hm_open.
int hm_available(void);
int hm_is(void *h);
void *hm_open(const char *url, const char *headers, int64_t resume_ms, const char *audio_urls);
void hm_close(void *h);
void hm_play(void *h, int play);
void hm_set_background(void *h, int bg);
void hm_seek(void *h, int64_t ms);
void hm_speed(void *h, float speed);
void hm_volume(void *h, float vol);
void hm_state(void *h, HvState *o);
int hm_frame(void *h, uint8_t *dst, size_t cap, int *w, int *hh);
int hm_tracks_raw(void *h, char *dst, size_t cap);
void hm_set_track(void *h, int kind, int mpv_id);
int hm_cue(void *h, char *dst, size_t cap);
int hm_stats(void *h, char *dst, size_t cap);
