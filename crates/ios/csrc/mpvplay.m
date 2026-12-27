// The fallback player: libmpv (FFmpeg + dav1d inside) for what AVPlayer cannot play (AV1 on a chip with no
// AV1 decoder, mkv, webm, DASH, VP9, opus, flac ...). It draws into an off-screen OpenGL ES surface and the
// pictures are read back as RGBA for the app to draw itself, as with AVPlayer. Built only when the build is given
// the libmpv files (HOLO_MPV); otherwise hm_available() says 0 and nothing else is called.
#import <Foundation/Foundation.h>
#include <string.h>
#include "hv_common.h"

#ifndef HOLO_MPV
int hm_available(void) { return 0; }
int hm_is(void *h) { return 0; }
void *hm_open(const char *url, const char *headers, int64_t resume_ms, const char *audio_urls) { return NULL; }
void hm_close(void *h) {}
void hm_play(void *h, int play) {}
void hm_set_background(void *h, int bg) {}
void hm_seek(void *h, int64_t ms) {}
void hm_speed(void *h, float speed) {}
void hm_volume(void *h, float vol) {}
void hm_state(void *h, HvState *o) { memset(o, 0, sizeof(*o)); }
int hm_frame(void *h, uint8_t *dst, size_t cap, int *w, int *hh) { return 0; }
int hm_tracks_raw(void *h, char *dst, size_t cap) { return 0; }
void hm_set_track(void *h, int kind, int mpv_id) {}
void hm_set_ext_sub(void *h, const char *path) {}
int hm_cue(void *h, char *dst, size_t cap) { return 0; }
int hm_stats(void *h, char *dst, size_t cap) { return 0; }
#else

#import <AVFoundation/AVFoundation.h>
#import <OpenGLES/EAGL.h>
#import <QuartzCore/QuartzCore.h>
#import <CoreVideo/CoreVideo.h>
#import <OpenGLES/ES2/glext.h>
#import <OpenGLES/ES3/gl.h>
#include <dlfcn.h>
#include <mpv/client.h>
#include <mpv/render_gl.h>

#pragma clang diagnostic ignored "-Wdeprecated-declarations"

#define MAX_W 1920

@interface HoloMpv : NSObject {
@public
    mpv_handle *m;
    mpv_render_context *rc;
    EAGLContext *gl;
    dispatch_queue_t q;
    CVOpenGLESTextureCacheRef cache;
    CVPixelBufferRef slot_pb[3];     // the pictures are drawn straight into these (shared with the CPU), no read-back through GL
    CVOpenGLESTextureRef slot_tex[3];
    GLuint slot_fbo[3];
    GLsync slot_fence[3];
    int slot_next, slot_unread[3], unread_n;   // the slot drawn next; the slots drawn and not taken yet, oldest first
    int fw, fh;
    NSLock *lock;
    uint8_t *pub;      // the newest picture (RGBA), guarded by `lock`
    size_t pub_cap;
    int pub_w, pub_h, pub_new;
    int failed, ended_flag, paused, closing, backgrounded, file_loaded;
    char err[320], note[320];
    NSString *cue;
    int cue_changed;
    NSLock *sub_lock;
    int64_t ext_sub_id;
    NSString *pending_ext_sub;
    NSThread *events;
    int64_t frames_drawn;
    int64_t render_count;
    double mpv_ms_sum;      // of which in mpv's own drawing
    double render_ms_sum;   // time spent drawing and reading back, summed over frames_drawn
}
@end

@implementation HoloMpv
@end

static void *gl_proc(void *ctx, const char *name) { return dlsym(RTLD_DEFAULT, name); }

static void free_slots(HoloMpv *s) {
    for (int i = 0; i < 3; i++) {
        if (s->slot_fence[i]) { glDeleteSync(s->slot_fence[i]); s->slot_fence[i] = NULL; }
        if (s->slot_fbo[i]) { glDeleteFramebuffers(1, &s->slot_fbo[i]); s->slot_fbo[i] = 0; }
        if (s->slot_tex[i]) { CFRelease(s->slot_tex[i]); s->slot_tex[i] = NULL; }
        if (s->slot_pb[i]) { CVPixelBufferRelease(s->slot_pb[i]); s->slot_pb[i] = NULL; }
    }
    s->unread_n = 0;
    s->slot_next = 0;
    if (s->cache) CVOpenGLESTextureCacheFlush(s->cache, 0);
}

static int make_slots(HoloMpv *s, int tw, int th) {
    free_slots(s);
    if (!s->cache && CVOpenGLESTextureCacheCreate(kCFAllocatorDefault, NULL, s->gl, NULL, &s->cache) != kCVReturnSuccess) return 0;
    NSDictionary *attrs = @{(id)kCVPixelBufferIOSurfacePropertiesKey : @{}, (id)kCVPixelBufferOpenGLESCompatibilityKey : @YES};
    for (int i = 0; i < 3; i++) {
        if (CVPixelBufferCreate(kCFAllocatorDefault, tw, th, kCVPixelFormatType_32BGRA, (__bridge CFDictionaryRef)attrs, &s->slot_pb[i]) != kCVReturnSuccess) return 0;
        if (CVOpenGLESTextureCacheCreateTextureFromImage(kCFAllocatorDefault, s->cache, s->slot_pb[i], NULL, GL_TEXTURE_2D, GL_RGBA, tw, th, GL_BGRA_EXT, GL_UNSIGNED_BYTE, 0, &s->slot_tex[i]) != kCVReturnSuccess) return 0;
        glBindTexture(CVOpenGLESTextureGetTarget(s->slot_tex[i]), CVOpenGLESTextureGetName(s->slot_tex[i]));
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        glGenFramebuffers(1, &s->slot_fbo[i]);
        glBindFramebuffer(GL_FRAMEBUFFER, s->slot_fbo[i]);
        glFramebufferTexture2D(GL_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, CVOpenGLESTextureGetName(s->slot_tex[i]), 0);
        if (glCheckFramebufferStatus(GL_FRAMEBUFFER) != GL_FRAMEBUFFER_COMPLETE) return 0;
    }
    s->fw = tw;
    s->fh = th;
    return 1;
}

// Takes the oldest drawn picture whose drawing the graphics chip has finished (the CPU copy: BGRA to RGBA).
static void take_finished(HoloMpv *s) {
    while (s->unread_n > 0) {
        int k = s->slot_unread[0];
        GLenum r = glClientWaitSync(s->slot_fence[k], 0, 0);
        if (r != GL_ALREADY_SIGNALED && r != GL_CONDITION_SATISFIED) {
            // More than two waiting: the oldest is waited for, so the queue does not grow.
            if (s->unread_n < 3) return;
            glClientWaitSync(s->slot_fence[k], GL_SYNC_FLUSH_COMMANDS_BIT, 20000000);
        }
        glDeleteSync(s->slot_fence[k]);
        s->slot_fence[k] = NULL;
        s->unread_n--;
        s->slot_unread[0] = s->slot_unread[1];
        s->slot_unread[1] = s->slot_unread[2];
        CVPixelBufferRef pb = s->slot_pb[k];
        CVPixelBufferLockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
        size_t pw = CVPixelBufferGetWidth(pb), ph = CVPixelBufferGetHeight(pb), stride = CVPixelBufferGetBytesPerRow(pb);
        const uint8_t *src = CVPixelBufferGetBaseAddress(pb);
        size_t need = pw * ph * 4;
        if (src) {
            [s->lock lock];
            if (s->pub_cap < need) {
                free(s->pub);
                s->pub = malloc(need);
                s->pub_cap = s->pub ? need : 0;
            }
            if (s->pub) {
                for (size_t y = 0; y < ph; y++) {
                    const uint8_t *sp = src + y * stride;
                    uint8_t *dp = s->pub + y * pw * 4;
                    for (size_t x = 0; x < pw; x++, sp += 4, dp += 4) {
                        dp[0] = sp[2];
                        dp[1] = sp[1];
                        dp[2] = sp[0];
                        dp[3] = 255;
                    }
                }
                s->pub_w = (int)pw;
                s->pub_h = (int)ph;
                s->pub_new = 1;
                s->frames_drawn++;
            }
            [s->lock unlock];
        }
        CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    }
}

static void render_now(HoloMpv *s) {
    if (s->closing || s->backgrounded || !s->rc) return;
    [EAGLContext setCurrentContext:s->gl];
    uint64_t fl = mpv_render_context_update(s->rc);
    CFTimeInterval t0 = CACurrentMediaTime();
    if (!(fl & MPV_RENDER_UPDATE_FRAME)) return;
    int64_t dw = 0, dh = 0;
    mpv_get_property(s->m, "dwidth", MPV_FORMAT_INT64, &dw);
    mpv_get_property(s->m, "dheight", MPV_FORMAT_INT64, &dh);
    if (dw <= 0 || dh <= 0) return;
    int tw = (int)dw, th = (int)dh;
    if (tw > MAX_W) { th = th * MAX_W / tw; tw = MAX_W; }
    if (tw != s->fw || th != s->fh) {
        if (!make_slots(s, tw, th)) { free_slots(s); return; }
    }
    // A slot still waiting to be taken is not drawn over: take what is finished first.
    take_finished(s);
    if (s->unread_n >= 3) return;
    int k = s->slot_next;
    s->slot_next = (k + 1) % 3;
    glBindFramebuffer(GL_FRAMEBUFFER, s->slot_fbo[k]);
    mpv_opengl_fbo f = {.fbo = (int)s->slot_fbo[k], .w = tw, .h = th, .internal_format = 0};
    int flip = 0;
    mpv_render_param p[] = {{MPV_RENDER_PARAM_OPENGL_FBO, &f}, {MPV_RENDER_PARAM_FLIP_Y, &flip}, {0}};
    CFTimeInterval t1 = CACurrentMediaTime();
    mpv_render_context_render(s->rc, p);
    s->mpv_ms_sum += (CACurrentMediaTime() - t1) * 1000.0;
    s->slot_fence[k] = glFenceSync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0);
    glFlush();
    s->slot_unread[s->unread_n++] = k;
    take_finished(s);
    s->render_ms_sum += (CACurrentMediaTime() - t0) * 1000.0;
    s->render_count++;
    mpv_render_context_report_swap(s->rc);
}

static void on_update(void *ctx) {
    HoloMpv *s = (__bridge HoloMpv *)ctx;
    dispatch_async(s->q, ^{ render_now(s); });
}

static void set_str(HoloMpv *s, const char *k, const char *v) { mpv_set_option_string(s->m, k, v); }

// A list option (headers, extra sound files) given as a list of text values.
static void set_list(HoloMpv *s, const char *name, NSArray<NSString *> *items) {
    if (!items.count) return;
    mpv_node list;
    list.format = MPV_FORMAT_NODE_ARRAY;
    mpv_node_list nl;
    nl.num = (int)items.count;
    mpv_node *vals = calloc(items.count, sizeof(mpv_node));
    for (NSUInteger i = 0; i < items.count; i++) {
        vals[i].format = MPV_FORMAT_STRING;
        vals[i].u.string = (char *)items[i].UTF8String;
    }
    nl.values = vals;
    nl.keys = NULL;
    list.u.list = &nl;
    mpv_set_option(s->m, name, MPV_FORMAT_NODE, &list);
    free(vals);
}

static void apply_ext_sub(HoloMpv *s, NSString *path) {
    if (!s || !s->m || s->closing) return;
    [s->sub_lock lock];
    if (s->ext_sub_id > 0) {
        char idbuf[24];
        snprintf(idbuf, sizeof idbuf, "%lld", (long long)s->ext_sub_id);
        const char *rm[] = {"sub-remove", idbuf, NULL};
        mpv_command(s->m, rm);
        s->ext_sub_id = 0;
    }
    if (path && path.length > 0) {
        const char *add[] = {"sub-add", path.UTF8String, "select", NULL};
        if (mpv_command(s->m, add) >= 0) {
            int64_t sid = 0;
            if (mpv_get_property(s->m, "sid", MPV_FORMAT_INT64, &sid) >= 0 && sid > 0) {
                s->ext_sub_id = sid;
            }
        }
    }
    [s->sub_lock unlock];
}

static void event_loop(HoloMpv *s) {
    @autoreleasepool {
        while (!s->closing) {
            mpv_event *e = mpv_wait_event(s->m, 0.3);
            if (!e || e->event_id == MPV_EVENT_NONE) continue;
            if (e->event_id == MPV_EVENT_SHUTDOWN) break;
            if (e->event_id == MPV_EVENT_FILE_LOADED) {
                [s->lock lock];
                s->file_loaded = 1;
                NSString *pend = s->pending_ext_sub;
                s->pending_ext_sub = nil;
                [s->lock unlock];
                if (pend) {
                    apply_ext_sub(s, pend);
                }
            } else if (e->event_id == MPV_EVENT_END_FILE) {
                mpv_event_end_file *ef = e->data;
                if (ef->reason == MPV_END_FILE_REASON_ERROR) {
                    s->failed = 1;
                    snprintf(s->err, sizeof(s->err), "This video can't be played (%s; %s)", mpv_error_string(ef->error), s->note);
                }
            } else if (e->event_id == MPV_EVENT_LOG_MESSAGE) {
                mpv_event_log_message *lm = e->data;
                if (lm->log_level <= MPV_LOG_LEVEL_WARN) {
                    NSString *t = [[NSString stringWithUTF8String:lm->text] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
                    snprintf(s->note, sizeof(s->note), "%s: %s", lm->prefix, t.UTF8String);
                }
            } else if (e->event_id == MPV_EVENT_PROPERTY_CHANGE) {
                mpv_event_property *pr = e->data;
                if (!strcmp(pr->name, "sub-text") && pr->format == MPV_FORMAT_STRING) {
                    NSString *t = [NSString stringWithUTF8String:*(char **)pr->data ?: ""];
                    [s->lock lock];
                    s->cue = t ?: @"";
                    s->cue_changed = 1;
                    [s->lock unlock];
                }
            }
        }
    }
}

int hm_available(void) { return 1; }
int hm_is(void *h) { return h && [(__bridge id)h isKindOfClass:[HoloMpv class]]; }

void *hm_open(const char *url, const char *headers, int64_t resume_ms, const char *audio_urls) {
    @autoreleasepool {
        HoloMpv *s = [HoloMpv new];
        s->lock = [NSLock new];
        s->sub_lock = [NSLock new];
        s->cue = @"";
        dispatch_queue_attr_t qattr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        s->q = dispatch_queue_create("holo.mpv.render", qattr);
        s->m = mpv_create();
        if (!s->m) return NULL;
        set_str(s, "config", "no");
        set_str(s, "terminal", "no");
        set_str(s, "load-scripts", "no");
        set_str(s, "ytdl", "no");
        set_str(s, "osc", "no");
        set_str(s, "input-default-bindings", "no");
        set_str(s, "vo", "libmpv");
        set_str(s, "ao", "audiounit");
        set_str(s, "hwdec", "videotoolbox-copy");
        set_str(s, "keep-open", "yes");
        set_str(s, "idle", "yes");
        set_str(s, "sub-visibility", "yes");
        set_str(s, "save-position-on-quit", "no");
        set_str(s, "demuxer-max-bytes", "32MiB");
        set_str(s, "demuxer-max-back-bytes", "4MiB");
        set_str(s, "cache", "yes");
        // The cheapest drawing: no extra filtering, dithering or debanding (the picture is drawn at its own size).
        set_str(s, "scale", "bilinear");
        set_str(s, "dscale", "bilinear");
        set_str(s, "cscale", "bilinear");
        set_str(s, "dither", "no");
        set_str(s, "deband", "no");
        set_str(s, "correct-downscaling", "no");
        set_str(s, "blend-subtitles", "no");
        set_str(s, "network-timeout", "30");
        set_str(s, "tls-verify", "yes");
        NSString *ca = [[NSBundle mainBundle] pathForResource:@"cacert" ofType:@"pem"];
        if (ca) set_str(s, "tls-ca-file", ca.UTF8String);
        if (resume_ms > 0) {
            char b[32];
            snprintf(b, sizeof b, "%.3f", resume_ms / 1000.0);
            set_str(s, "start", b);
        }
        NSMutableArray *hs = [NSMutableArray array];
        for (NSString *line in [[NSString stringWithUTF8String:headers] componentsSeparatedByString:@"\n"]) {
            NSRange sep = [line rangeOfString:@": "];
            if (sep.location == NSNotFound) continue;
            NSString *key = [[line substringToIndex:sep.location] lowercaseString];
            NSString *value = [line substringFromIndex:sep.location + sep.length];
            // libavformat's nested HLS requests also use these network options.
            if ([key isEqualToString:@"user-agent"]) set_str(s, "user-agent", value.UTF8String);
            else if ([key isEqualToString:@"referer"]) set_str(s, "referrer", value.UTF8String);
            else [hs addObject:line];
        }
        set_list(s, "http-header-fields", hs);
        NSMutableArray *as = [NSMutableArray array];
        for (NSString *u in [[NSString stringWithUTF8String:audio_urls ?: ""] componentsSeparatedByString:@"\n"]) {
            if (u.length) [as addObject:u];
        }
        set_list(s, "audio-files", as);
        if (mpv_initialize(s->m) < 0) { mpv_terminate_destroy(s->m); return NULL; }
        mpv_request_log_messages(s->m, "warn");
        mpv_observe_property(s->m, 0, "sub-text", MPV_FORMAT_STRING);
        s->gl = [[EAGLContext alloc] initWithAPI:kEAGLRenderingAPIOpenGLES3];
        if (!s->gl) { mpv_terminate_destroy(s->m); return NULL; }
        __block int rcok = -1;
        dispatch_sync(s->q, ^{
            [EAGLContext setCurrentContext:s->gl];
            mpv_opengl_init_params init = {.get_proc_address = gl_proc, .get_proc_address_ctx = NULL};
            mpv_render_param p[] = {{MPV_RENDER_PARAM_API_TYPE, MPV_RENDER_API_TYPE_OPENGL}, {MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &init}, {0}};
            rcok = mpv_render_context_create(&s->rc, s->m, p);
        });
        if (rcok < 0) { mpv_terminate_destroy(s->m); return NULL; }
        void *retained = (void *)CFBridgingRetain(s);
        mpv_render_context_set_update_callback(s->rc, on_update, retained);
        s->events = [[NSThread alloc] initWithBlock:^{ event_loop(s); }];
        s->events.name = @"holo-mpv-events";
        s->events.qualityOfService = NSQualityOfServiceUtility;
        [s->events start];
        NSError *err = nil;
        [[AVAudioSession sharedInstance] setCategory:AVAudioSessionCategoryPlayback error:&err];
        [[AVAudioSession sharedInstance] setActive:YES error:&err];
        const char *cmd[] = {"loadfile", url, NULL};
        if (mpv_command(s->m, cmd) < 0) {
            hm_close(retained);
            return NULL;
        }
        return retained;
    }
}

void hm_close(void *h) {
    if (!h) return;
    HoloMpv *s = (HoloMpv *)CFBridgingRelease(h);
    s->closing = 1;
    // The event reader must leave mpv before its handle is destroyed.
    mpv_wakeup(s->m);
    while (s->events && !s->events.isFinished) [NSThread sleepForTimeInterval:0.001];
    mpv_render_context_set_update_callback(s->rc, NULL, NULL);
    dispatch_sync(s->q, ^{
        [EAGLContext setCurrentContext:s->gl];
        mpv_render_context_free(s->rc);
        s->rc = NULL;
        free_slots(s);
        if (s->cache) { CFRelease(s->cache); s->cache = NULL; }
        [EAGLContext setCurrentContext:nil];
    });
    mpv_terminate_destroy(s->m);
    s->m = NULL;
    free(s->pub);
    s->pub = NULL;
    [[AVAudioSession sharedInstance] setActive:NO withOptions:AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation error:nil];
}

static double get_d(HoloMpv *s, const char *k, double dflt) {
    double d = dflt;
    return mpv_get_property(s->m, k, MPV_FORMAT_DOUBLE, &d) < 0 ? dflt : d;
}
static int get_f(HoloMpv *s, const char *k) {
    int f = 0;
    mpv_get_property(s->m, k, MPV_FORMAT_FLAG, &f);
    return f;
}

void hm_play(void *h, int play) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    if (play) {
        NSError *err = nil;
        [[AVAudioSession sharedInstance] setCategory:AVAudioSessionCategoryPlayback error:&err];
        [[AVAudioSession sharedInstance] setActive:YES error:&err];
        if (get_f(s, "eof-reached")) {
            const char *c[] = {"seek", "0", "absolute", NULL};
            mpv_command(s->m, c);
        }
    }
    int pause = !play;
    s->paused = pause;
    mpv_set_property(s->m, "pause", MPV_FORMAT_FLAG, &pause);
}

void hm_set_background(void *h, int bg) {
    if (!h) return;
    HoloMpv *s = (__bridge HoloMpv *)h;
    s->backgrounded = bg;
    if (bg) {
        dispatch_sync(s->q, ^{
            if (s->gl) {
                [EAGLContext setCurrentContext:s->gl];
                glFinish();
                [EAGLContext setCurrentContext:nil];
            }
        });
    } else if (!s->closing && s->rc) {
        dispatch_async(s->q, ^{ render_now(s); });
    }
}

void hm_seek(void *h, int64_t ms) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    char b[32];
    snprintf(b, sizeof b, "%.3f", (ms < 0 ? 0 : ms) / 1000.0);
    const char *c[] = {"seek", b, "absolute+exact", NULL};
    mpv_command_async(s->m, 0, c);
}

void hm_speed(void *h, float speed) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    double d = speed;
    mpv_set_property(s->m, "speed", MPV_FORMAT_DOUBLE, &d);
}

void hm_volume(void *h, float vol) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    double d = vol * 100.0;
    mpv_set_property(s->m, "volume", MPV_FORMAT_DOUBLE, &d);
}

void hm_state(void *h, HvState *o) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    memset(o, 0, sizeof(*o));
    if (s->failed) {
        o->failed = 1;
        strlcpy(o->err, s->err, sizeof(o->err));
    } else {
        strlcpy(o->err, s->note, sizeof(o->err));
    }
    double pos = get_d(s, "time-pos", 0), dur = get_d(s, "duration", 0);
    o->pos_ms = (int64_t)(pos * 1000.0);
    o->dur_ms = dur > 0 ? (int64_t)(dur * 1000.0) : 0;
    int64_t w = 0, hh = 0;
    mpv_get_property(s->m, "dwidth", MPV_FORMAT_INT64, &w);
    mpv_get_property(s->m, "dheight", MPV_FORMAT_INT64, &hh);
    o->w = (int)w;
    o->h = (int)hh;
    o->ended = get_f(s, "eof-reached");
    int paused = get_f(s, "pause");
    o->playing = !paused && !o->ended && !o->failed;
    o->buffering = o->playing && !o->failed && (get_f(s, "paused-for-cache") || get_f(s, "core-idle"));
    if (o->playing && pos > 3.0) {
        char *a = mpv_get_property_string(s->m, "current-tracks/audio/id");
        o->sound = a ? 1 : 2;
        if (a) mpv_free(a);
    }
}

int hm_frame(void *h, uint8_t *dst, size_t cap, int *w, int *hh) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    int ok = 0;
    [s->lock lock];
    if (s->pub_new && s->pub) {
        size_t n = (size_t)s->pub_w * s->pub_h * 4;
        if (n <= cap) {
            memcpy(dst, s->pub, n);
            for (size_t i = 3; i < n; i += 4) dst[i] = 255;
            *w = s->pub_w;
            *hh = s->pub_h;
            ok = 1;
        }
        s->pub_new = 0;
    }
    [s->lock unlock];
    return ok;
}

// mpv's own track list (JSON); the app's numbering is made from it in Rust.
int hm_tracks_raw(void *h, char *dst, size_t cap) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    char *j = mpv_get_property_string(s->m, "track-list");
    if (!j) return 0;
    strlcpy(dst, j, cap);
    mpv_free(j);
    return 1;
}

// kind 0 = sound, 1 = subtitles; mpv_id < 0 turns it off.
void hm_set_track(void *h, int kind, int mpv_id) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    char b[16];
    if (mpv_id < 0) strlcpy(b, "no", sizeof b); else snprintf(b, sizeof b, "%d", mpv_id);
    mpv_set_property_string(s->m, kind ? "sid" : "aid", b);
    if (kind) {
        [s->lock lock];
        s->cue = @"";
        s->cue_changed = 1;
        [s->lock unlock];
    }
}

void hm_set_ext_sub(void *h, const char *path) {
    if (!h || !hm_is(h)) return;
    HoloMpv *s = (__bridge HoloMpv *)h;
    NSString *p = (path && *path) ? [NSString stringWithUTF8String:path] : @"";
    int loaded = 0;
    [s->lock lock];
    loaded = s->file_loaded;
    if (!loaded) {
        s->pending_ext_sub = p;
    }
    [s->lock unlock];
    if (loaded) {
        apply_ext_sub(s, p);
    }
}

int hm_cue(void *h, char *dst, size_t cap) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    // The text mpv has decoded for the moment (the app draws it itself; mpv draws none).
    char *t = mpv_get_property_string(s->m, "sub-text");
    NSString *now = t ? [NSString stringWithUTF8String:t] : @"";
    if (t) mpv_free(t);
    int r = 0;
    [s->lock lock];
    if (!now) now = @"";
    if (![now isEqualToString:s->cue ?: @""] || s->cue_changed) {
        s->cue = now;
        s->cue_changed = 0;
        strlcpy(dst, now.UTF8String, cap);
        r = 1;
    }
    [s->lock unlock];
    return r;
}

// One line of numbers for the log: pictures drawn, frames dropped, the decoder, the picture rate.
int hm_stats(void *h, char *dst, size_t cap) {
    HoloMpv *s = (__bridge HoloMpv *)h;
    int64_t vo = 0, dec = 0, dw = 0, dh = 0;
    mpv_get_property(s->m, "vo-drop-frame-count", MPV_FORMAT_INT64, &vo);
    mpv_get_property(s->m, "decoder-frame-drop-count", MPV_FORMAT_INT64, &dec);
    mpv_get_property(s->m, "dwidth", MPV_FORMAT_INT64, &dw);
    mpv_get_property(s->m, "dheight", MPV_FORMAT_INT64, &dh);
    int64_t delayed = 0;
    mpv_get_property(s->m, "vo-delayed-frame-count", MPV_FORMAT_INT64, &delayed);
    // The average brightness of a sample of the newest picture (0 to 255): tells a black picture from a real one.
    long long sum = 0, cnt = 0;
    [s->lock lock];
    if (s->pub) {
        size_t n = (size_t)s->pub_w * s->pub_h;
        for (size_t i = 0; i < n; i += 997) { sum += s->pub[i * 4] + s->pub[i * 4 + 1] + s->pub[i * 4 + 2]; cnt += 3; }
    }
    [s->lock unlock];
    char *sidv = mpv_get_property_string(s->m, "sid");
    char *stext = mpv_get_property_string(s->m, "sub-text");
    char *codec = mpv_get_property_string(s->m, "video-codec");
    char *hw = mpv_get_property_string(s->m, "hwdec-current");
    snprintf(dst, cap, "at %.1f s, brightness %lld, %lldx%lld, dropped by the screen %lld, by the decoder %lld, delayed %lld, drawn %lld (%.1f ms each, %.1f of it in mpv), fps %.1f, decoder %s, hwdec %s, sid %s, sub-text [%s]", get_d(s, "time-pos", 0), cnt ? sum / cnt : -1, (long long)dw, (long long)dh, (long long)vo, (long long)dec, (long long)delayed, (long long)s->frames_drawn, s->render_count ? s->render_ms_sum / s->render_count : 0.0, s->render_count ? s->mpv_ms_sum / s->render_count : 0.0, get_d(s, "estimated-vf-fps", 0), codec ?: "?", hw ?: "no", sidv ?: "-", stext ?: "-");
    if (sidv) mpv_free(sidv);
    if (stext) mpv_free(stext);
    if (codec) mpv_free(codec);
    if (hw) mpv_free(hw);
    return 1;
}
#endif
