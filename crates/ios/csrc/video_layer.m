// Direct iOS hardware Display Engine video overlays positioned behind `HoloView`'s `CAMetalLayer`:
// 1. `HoloAVPlayerView` (`AVPlayerLayer`): zero-copy `AVPlayer -> Display Engine` for MP4/MOV/M4V/HLS
//    streams with Apple Audio DSP offload (~0.12% App CPU, 0 Metal frames, 0 Hz CADisplayLink).
// 2. `HoloVideoLayerView` (`AVSampleBufferDisplayLayer`): zero-copy `VideoToolbox CVPixelBuffer ->
//    Display Engine` for MKV/AV1/HEVC/ASS via `holo-player`.

#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <QuartzCore/QuartzCore.h>
#import <UIKit/UIKit.h>
#include <os/lock.h>
#include <stdint.h>

@interface HoloVideoLayerView : UIView
@end

@implementation HoloVideoLayerView
+ (Class)layerClass {
    return [AVSampleBufferDisplayLayer class];
}
@end

@interface HoloAVPlayerView : UIView
@end

@implementation HoloAVPlayerView
+ (Class)layerClass {
    return [AVPlayerLayer class];
}
@end

static os_unfair_lock g_lock = OS_UNFAIR_LOCK_INIT;
static __weak HoloVideoLayerView *g_video_view = nil;
static __weak HoloAVPlayerView *g_avplayer_view = nil;
static __weak UIView *g_metal_view = nil;
static __weak AVSampleBufferDisplayLayer *g_video_layer = nil;
static __weak AVPlayer *g_attached_avplayer = nil;
static int g_sample_active = 0;
static int g_avplayer_active = 0;
static CMVideoFormatDescriptionRef g_fmt_desc = NULL;
static int g_fmt_w = 0;
static int g_fmt_h = 0;
static OSType g_fmt_pix = 0;

static void apply_overlay_views(HoloVideoLayerView *vv, HoloAVPlayerView *avv, UIView *mv, int sample_on, int av_on, AVPlayer *player, BOOL update_player) {
    if (!vv || !mv) return;
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    if (avv && update_player) {
        ((AVPlayerLayer *)avv.layer).player = player;
    }
    vv.hidden = !sample_on;
    if (avv) avv.hidden = !av_on;
    BOOL transparent = (sample_on != 0) || (av_on != 0);
    mv.opaque = !transparent;
    mv.backgroundColor = transparent ? [UIColor clearColor] : [UIColor blackColor];
    if ([mv.layer isKindOfClass:[CAMetalLayer class]]) {
        ((CAMetalLayer *)mv.layer).opaque = !transparent;
    }
    [CATransaction commit];
}

static BOOL video_layer_is_failed(AVSampleBufferDisplayLayer *layer) {
    if (@available(iOS 17.0, *)) {
        return layer.sampleBufferRenderer.status == AVQueuedSampleBufferRenderingStatusFailed;
    }
    return layer.status == AVQueuedSampleBufferRenderingStatusFailed;
}

static void video_layer_flush_impl(AVSampleBufferDisplayLayer *layer, BOOL remove_image) {
    if (!layer) return;
    if (@available(iOS 17.0, *)) {
        if (remove_image) {
            [layer.sampleBufferRenderer flushWithRemovalOfDisplayedImage:YES completionHandler:nil];
        } else {
            [layer.sampleBufferRenderer flush];
        }
    } else {
        if (remove_image) {
            [layer flushAndRemoveImage];
        } else {
            [layer flush];
        }
    }
}

void holo_ios_video_layer_attach(void *root_view_ptr, void *metal_view_ptr) {
    if (!root_view_ptr || !metal_view_ptr) return;
    UIView *root = (__bridge UIView *)root_view_ptr;
    UIView *metal = (__bridge UIView *)metal_view_ptr;

    HoloAVPlayerView *avv = [[HoloAVPlayerView alloc] initWithFrame:root.bounds];
    avv.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    avv.userInteractionEnabled = NO;
    avv.hidden = YES;
    avv.opaque = YES;
    avv.backgroundColor = [UIColor blackColor];
    AVPlayerLayer *av_layer = (AVPlayerLayer *)avv.layer;
    av_layer.videoGravity = AVLayerVideoGravityResizeAspect;
    av_layer.backgroundColor = [UIColor blackColor].CGColor;

    HoloVideoLayerView *vv = [[HoloVideoLayerView alloc] initWithFrame:root.bounds];
    vv.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    vv.userInteractionEnabled = NO;
    vv.hidden = YES;
    vv.opaque = YES;
    vv.backgroundColor = [UIColor blackColor];

    AVSampleBufferDisplayLayer *layer = (AVSampleBufferDisplayLayer *)vv.layer;
    layer.videoGravity = AVLayerVideoGravityResizeAspect;
    layer.backgroundColor = [UIColor blackColor].CGColor;
    if (@available(iOS 13.0, *)) {
        layer.preventsCapture = NO;
    }
    if (@available(iOS 14.5, *)) {
        layer.preventsDisplaySleepDuringVideoPlayback = NO;
    }

    [root insertSubview:avv belowSubview:metal];
    [root insertSubview:vv belowSubview:metal];

    os_unfair_lock_lock(&g_lock);
    g_video_view = vv;
    g_avplayer_view = avv;
    g_metal_view = metal;
    g_video_layer = layer;
    g_sample_active = 0;
    g_avplayer_active = 0;
    g_attached_avplayer = nil;
    os_unfair_lock_unlock(&g_lock);
}

void holo_ios_video_layer_set_active(int active) {
    void (^apply)(void) = ^{
        os_unfair_lock_lock(&g_lock);
        int av_on = g_avplayer_active;
        // When activating AVSampleBufferDisplayLayer directly, take over from any hidden AVPlayerLayer;
        // when deactivating with an active AVPlayerLayer (e.g. direct AVPlayerLayer startup), leave it shown.
        if (active) {
            g_sample_active = 1;
            g_avplayer_active = 0;
            g_attached_avplayer = nil;
            av_on = 0;
        } else {
            g_sample_active = 0;
        }
        int sample_on = g_sample_active;
        HoloVideoLayerView *vv = g_video_view;
        HoloAVPlayerView *avv = g_avplayer_view;
        UIView *mv = g_metal_view;
        os_unfair_lock_unlock(&g_lock);
        apply_overlay_views(vv, avv, mv, sample_on, av_on, nil, active != 0);
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

void holo_ios_avplayer_layer_set_player(void *avplayer_ptr) {
    AVPlayer *strong_player = avplayer_ptr ? (__bridge AVPlayer *)avplayer_ptr : nil;
    void (^apply)(void) = ^{
        os_unfair_lock_lock(&g_lock);
        g_avplayer_active = (strong_player != nil) ? 1 : 0;
        if (strong_player != nil) {
            g_sample_active = 0;
        }
        g_attached_avplayer = strong_player;
        int sample_on = g_sample_active;
        int av_on = g_avplayer_active;
        HoloVideoLayerView *vv = g_video_view;
        HoloAVPlayerView *avv = g_avplayer_view;
        UIView *mv = g_metal_view;
        os_unfair_lock_unlock(&g_lock);
        apply_overlay_views(vv, avv, mv, sample_on, av_on, strong_player, YES);
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

void holo_ios_avplayer_layer_clear(void *avplayer_ptr) {
    if (!avplayer_ptr) return;
    AVPlayer *target = (__bridge AVPlayer *)avplayer_ptr;
    void (^apply)(void) = ^{
        os_unfair_lock_lock(&g_lock);
        if (g_attached_avplayer != target) {
            os_unfair_lock_unlock(&g_lock);
            return;
        }
        g_avplayer_active = 0;
        g_attached_avplayer = nil;
        int sample_on = g_sample_active;
        HoloVideoLayerView *vv = g_video_view;
        HoloAVPlayerView *avv = g_avplayer_view;
        UIView *mv = g_metal_view;
        os_unfair_lock_unlock(&g_lock);
        apply_overlay_views(vv, avv, mv, sample_on, 0, nil, YES);
    };
    if ([NSThread isMainThread]) {
        apply();
    } else {
        dispatch_async(dispatch_get_main_queue(), apply);
    }
}

void holo_ios_video_layer_flush(int remove_image) {
    os_unfair_lock_lock(&g_lock);
    AVSampleBufferDisplayLayer *layer = g_video_layer;
    if (remove_image && g_fmt_desc) {
        CFRelease(g_fmt_desc);
        g_fmt_desc = NULL;
        g_fmt_w = 0;
        g_fmt_h = 0;
        g_fmt_pix = 0;
    }
    os_unfair_lock_unlock(&g_lock);
    video_layer_flush_impl(layer, remove_image != 0);
}

int holo_ios_video_layer_enqueue(void *cv_pixel_buffer, int64_t pts_ms, int64_t dur_ms) {
    if (!cv_pixel_buffer) return 0;
    CVPixelBufferRef pb = (CVPixelBufferRef)cv_pixel_buffer;

    os_unfair_lock_lock(&g_lock);
    AVSampleBufferDisplayLayer *layer = g_video_layer;
    os_unfair_lock_unlock(&g_lock);
    if (!layer) return 0;

    if (video_layer_is_failed(layer)) {
        video_layer_flush_impl(layer, NO);
        if (video_layer_is_failed(layer)) {
            return 0;
        }
    }

    int w = (int)CVPixelBufferGetWidth(pb);
    int h = (int)CVPixelBufferGetHeight(pb);
    OSType pix = CVPixelBufferGetPixelFormatType(pb);
    if (w <= 0 || h <= 0) return 0;

    CMVideoFormatDescriptionRef desc = NULL;
    os_unfair_lock_lock(&g_lock);
    if (!g_fmt_desc || g_fmt_w != w || g_fmt_h != h || g_fmt_pix != pix) {
        if (g_fmt_desc) {
            CFRelease(g_fmt_desc);
            g_fmt_desc = NULL;
        }
        OSStatus fst = CMVideoFormatDescriptionCreateForImageBuffer(kCFAllocatorDefault, pb, &g_fmt_desc);
        if (fst != noErr || !g_fmt_desc) {
            g_fmt_w = 0;
            g_fmt_h = 0;
            g_fmt_pix = 0;
            os_unfair_lock_unlock(&g_lock);
            return 0;
        }
        g_fmt_w = w;
        g_fmt_h = h;
        g_fmt_pix = pix;
    }
    desc = (CMVideoFormatDescriptionRef)CFRetain(g_fmt_desc);
    os_unfair_lock_unlock(&g_lock);

    CMSampleTimingInfo timing;
    timing.duration = (dur_ms > 0) ? CMTimeMake(dur_ms * 1000, 1000000) : kCMTimeInvalid;
    timing.presentationTimeStamp = CMTimeMake(pts_ms * 1000, 1000000);
    timing.decodeTimeStamp = kCMTimeInvalid;

    CMSampleBufferRef sbuf = NULL;
    OSStatus st = CMSampleBufferCreateReadyWithImageBuffer(kCFAllocatorDefault, pb, desc, &timing, &sbuf);
    CFRelease(desc);
    if (st != noErr || !sbuf) {
        return 0;
    }

    CFArrayRef attachments = CMSampleBufferGetSampleAttachmentsArray(sbuf, true);
    if (attachments && CFArrayGetCount(attachments) > 0) {
        CFMutableDictionaryRef dict = (CFMutableDictionaryRef)CFArrayGetValueAtIndex(attachments, 0);
        CFDictionarySetValue(dict, kCMSampleAttachmentKey_DisplayImmediately, kCFBooleanTrue);
    }

    if (@available(iOS 17.0, *)) {
        [layer.sampleBufferRenderer enqueueSampleBuffer:sbuf];
    } else {
        [layer enqueueSampleBuffer:sbuf];
    }
    CFRelease(sbuf);

    return video_layer_is_failed(layer) ? 0 : 1;
}
