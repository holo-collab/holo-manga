// The iPhone's video: AVPlayer (the phone's own video chip does the decoding) with the pictures
// taken out of it as BGRA frames for the app to draw itself, under its own controls. Every call
// is made on the main thread. C interface for video.rs.
#import <AVFoundation/AVFoundation.h>
#import <UIKit/UIKit.h>
#import <CoreVideo/CoreVideo.h>
#import <CoreMedia/CoreMedia.h>
#import <VideoToolbox/VideoToolbox.h>
#include <stdint.h>
#include <string.h>

static UIView *caption_box = nil;
static int kHoloVideoKvoCtx = 0;

extern void holo_ios_avplayer_layer_set_player(void *avplayer_ptr);
extern void holo_ios_avplayer_layer_clear(void *avplayer_ptr);

#include "hv_common.h"

@interface HoloVideo : NSObject <AVPlayerItemLegibleOutputPushDelegate, AVAssetResourceLoaderDelegate>
@property(strong) NSData *masterData; // a master playlist made by the app, served for the address holo-master://
@property(strong) AVPlayer *player;
@property(strong) AVPlayerItem *item;
@property(strong) AVPlayerItemVideoOutput *out;
@property(assign) int directLayer;
@property(assign) int dirty;
@property(assign) int tracksDirty;
@property(assign) int kvoAttached;
@property(assign) void (*wakeCb)(void);
@property(strong) id timeObs;
@property(assign) int ended;
@property(assign) int paused;
@property(strong) id endObs;
@property(strong) AVPlayerItemLegibleOutput *legible;
@property(copy) NSString *cue;     // the subtitle line on screen now ("" when none)
@property(assign) int cueChanged;  // the line changed since hv_cue last looked
@end

@implementation HoloVideo
- (void)notifyWake {
    void (*cb)(void) = self.wakeCb;
    if (!cb) return;
    if ([NSThread isMainThread]) {
        cb();
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{ cb(); });
    }
}

- (void)markDirty:(int)tracks {
    self.dirty = 1;
    if (tracks) self.tracksDirty = 1;
    [self notifyWake];
}

- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object change:(NSDictionary<NSKeyValueChangeKey, id> *)change context:(void *)context {
    if (context != &kHoloVideoKvoCtx) {
        [super observeValueForKeyPath:keyPath ofObject:object change:change context:context];
        return;
    }
    int tracks = (object == self.item && [keyPath isEqualToString:@"status"] && self.item.status == AVPlayerItemStatusReadyToPlay);
    [self markDirty:tracks];
}

// The app's own master playlist (picture and separate sound named together), handed to the player in place of a download.
- (BOOL)resourceLoader:(AVAssetResourceLoader *)loader shouldWaitForLoadingOfRequestedResource:(AVAssetResourceLoadingRequest *)req {
    if (![req.request.URL.scheme isEqualToString:@"holo-master"] || !self.masterData) return NO;
    NSData *d = self.masterData;
    if (req.contentInformationRequest) {
        req.contentInformationRequest.contentType = @"application/vnd.apple.mpegurl";
        req.contentInformationRequest.contentLength = (long long)d.length;
        req.contentInformationRequest.byteRangeAccessSupported = NO;
    }
    if (req.dataRequest) {
        NSUInteger off = (NSUInteger)req.dataRequest.requestedOffset;
        if (off > d.length) off = d.length;
        [req.dataRequest respondWithData:[d subdataWithRange:NSMakeRange(off, d.length - off)]];
    }
    [req finishLoading];
    return YES;
}
// Subtitle lines of the chosen text track, as plain text; an empty list means the line ended.
- (void)legibleOutput:(AVPlayerItemLegibleOutput *)output didOutputAttributedStrings:(NSArray<NSAttributedString *> *)strings nativeSampleBuffers:(NSArray *)buffers forItemTime:(CMTime)time {
    NSMutableArray *lines = [NSMutableArray array];
    for (NSAttributedString *a in strings) {
        if (a.string.length) [lines addObject:a.string];
    }
    NSString *now = [lines componentsJoinedByString:@"\n"];
    if (![now isEqualToString:self.cue ?: @""]) {
        self.cue = now;
        self.cueChanged = 1;
        if (self.directLayer) [self markDirty:0];
    }
}
@end

void *hv_open_ex(const char *url, const char *headers, int64_t resume_ms, const char *master, int direct_layer, void (*wake_cb)(void)) {
    @autoreleasepool {
        (void)headers;
        NSString *u = [NSString stringWithUTF8String:url];
        NSURL *nsurl = [u hasPrefix:@"/"] ? [NSURL fileURLWithPath:u] : [NSURL URLWithString:u];
        if (!nsurl) return NULL;
        // Custom HTTP headers are injected by the Rust loopback HTTP/2 relay (`host.wrap_video`)
        // so AVPlayer uses only public AVFoundation APIs (no undocumented option keys).
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:nsurl options:nil];
        HoloVideo *v = [HoloVideo new];
        v.directLayer = direct_layer != 0;
        v.wakeCb = wake_cb;
        v.dirty = 1;
        if (master && master[0]) {
            v.masterData = [NSData dataWithBytes:master length:strlen(master)];
            [asset.resourceLoader setDelegate:v queue:dispatch_get_main_queue()];
        }
        v.item = [AVPlayerItem playerItemWithAsset:asset];
        if (!v.directLayer) {
            NSDictionary *attrs = @{(id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_32BGRA)};
            v.out = [[AVPlayerItemVideoOutput alloc] initWithPixelBufferAttributes:attrs];
            [v.item addOutput:v.out];
        }
        // Subtitle lines come out as text for the app to draw itself (the player draws none).
        v.legible = [[AVPlayerItemLegibleOutput alloc] init];
        v.legible.suppressesPlayerRendering = YES;
        [v.legible setDelegate:v queue:dispatch_get_main_queue()];
        [v.item addOutput:v.legible];
        v.player = [AVPlayer playerWithPlayerItem:v.item];
        v.player.automaticallyWaitsToMinimizeStalling = YES;
        if (v.directLayer) {
            v.player.preventsDisplaySleepDuringVideoPlayback = NO;
            [v.item addObserver:v forKeyPath:@"status" options:0 context:&kHoloVideoKvoCtx];
            [v.item addObserver:v forKeyPath:@"presentationSize" options:0 context:&kHoloVideoKvoCtx];
            [v.item addObserver:v forKeyPath:@"playbackLikelyToKeepUp" options:0 context:&kHoloVideoKvoCtx];
            [v.item addObserver:v forKeyPath:@"playbackBufferEmpty" options:0 context:&kHoloVideoKvoCtx];
            [v.player addObserver:v forKeyPath:@"timeControlStatus" options:0 context:&kHoloVideoKvoCtx];
            v.kvoAttached = 1;
            holo_ios_avplayer_layer_set_player((__bridge void *)v.player);
        }
        __weak HoloVideo *weak = v;
        v.endObs = [[NSNotificationCenter defaultCenter] addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:v.item queue:[NSOperationQueue mainQueue] usingBlock:^(NSNotification *n) {
            HoloVideo *strong = weak;
            if (!strong) return;
            strong.ended = 1;
            if (strong.directLayer) [strong markDirty:0];
        }];
        // Sound plays with the silent switch on, as a video app's does.
        NSError *err = nil;
        [[AVAudioSession sharedInstance] setCategory:AVAudioSessionCategoryPlayback error:&err];
        [[AVAudioSession sharedInstance] setActive:YES error:&err];
        if (resume_ms > 0) {
            [v.player seekToTime:CMTimeMake(resume_ms, 1000) toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
        }
        [v.player play];
        if (v.directLayer) {
            // One-shot check after 3.2s so `sound` (present/absent) logs once without any repeating timer.
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(3.2 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
                HoloVideo *strong = weak;
                if (strong) [strong markDirty:0];
            });
        }
        return (void *)CFBridgingRetain(v);
    }
}

void *hv_open(const char *url, const char *headers, int64_t resume_ms, const char *master) {
    return hv_open_ex(url, headers, resume_ms, master, 0, NULL);
}

void hv_close(void *h) {
    if (!h) return;
    caption_box.hidden = YES;
    if (hm_is(h)) return hm_close(h);
    HoloVideo *v = (HoloVideo *)CFBridgingRelease(h);
    v.wakeCb = NULL;
    if (v.timeObs) {
        [v.player removeTimeObserver:v.timeObs];
        v.timeObs = nil;
    }
    if (v.kvoAttached) {
        [v.item removeObserver:v forKeyPath:@"status" context:&kHoloVideoKvoCtx];
        [v.item removeObserver:v forKeyPath:@"presentationSize" context:&kHoloVideoKvoCtx];
        [v.item removeObserver:v forKeyPath:@"playbackLikelyToKeepUp" context:&kHoloVideoKvoCtx];
        [v.item removeObserver:v forKeyPath:@"playbackBufferEmpty" context:&kHoloVideoKvoCtx];
        [v.player removeObserver:v forKeyPath:@"timeControlStatus" context:&kHoloVideoKvoCtx];
        v.kvoAttached = 0;
    }
    [v.player pause];
    if (v.directLayer) {
        holo_ios_avplayer_layer_clear((__bridge void *)v.player);
    }
    if (v.endObs) [[NSNotificationCenter defaultCenter] removeObserver:v.endObs];
    if (v.out) [v.item removeOutput:v.out];
    if (v.legible) [v.item removeOutput:v.legible];
    [v.player replaceCurrentItemWithPlayerItem:nil];
    [[AVAudioSession sharedInstance] setActive:NO withOptions:AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation error:nil];
}

int hv_is_direct(void *h) {
    if (!h || hm_is(h)) return 0;
    HoloVideo *v = (__bridge HoloVideo *)h;
    return v.directLayer;
}

int hv_peek_dirty(void *h) {
    if (!h || hm_is(h)) return 1;
    HoloVideo *v = (__bridge HoloVideo *)h;
    if (!v.directLayer) return 1;
    return (v.dirty || v.cueChanged || v.tracksDirty) ? 1 : 0;
}

void hv_set_osd_visible(void *h, int visible) {
    if (!h || hm_is(h)) return;
    HoloVideo *v = (__bridge HoloVideo *)h;
    if (!v.directLayer) return;
    if (visible && !v.timeObs) {
        __weak HoloVideo *weak = v;
        v.timeObs = [v.player addPeriodicTimeObserverForInterval:CMTimeMake(1, 1) queue:dispatch_get_main_queue() usingBlock:^(CMTime time) {
            (void)time;
            HoloVideo *strong = weak;
            if (strong && !strong.paused && !strong.ended) {
                [strong markDirty:0];
            }
        }];
    } else if (!visible && v.timeObs) {
        [v.player removeTimeObserver:v.timeObs];
        v.timeObs = nil;
    }
}

void hv_play(void *h, int play) {
    if (hm_is(h)) return hm_play(h, play);
    HoloVideo *v = (__bridge HoloVideo *)h;
    v.paused = !play;
    if (play) {
        NSError *err = nil;
        [[AVAudioSession sharedInstance] setCategory:AVAudioSessionCategoryPlayback error:&err];
        [[AVAudioSession sharedInstance] setActive:YES error:&err];
        if (v.ended) {
            v.ended = 0;
            [v.player seekToTime:kCMTimeZero];
        }
        [v.player play];
    } else {
        [v.player pause];
    }
    if (v.directLayer) [v markDirty:0];
}

void hv_audio_session(int active) {
    @autoreleasepool {
        NSError *err = nil;
        if (active) {
            [[AVAudioSession sharedInstance] setCategory:AVAudioSessionCategoryPlayback error:&err];
            [[AVAudioSession sharedInstance] setActive:YES error:&err];
        } else {
            [[AVAudioSession sharedInstance] setActive:NO withOptions:AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation error:&err];
        }
    }
}

void hv_set_background(void *h, int bg) {
    if (!h) return;
    if (hm_is(h)) return hm_set_background(h, bg);
}

void hv_register_interruptions(void (*cb)(int began, int should_resume)) {
    static id interObs = nil;
    static id routeObs = nil;
    if (interObs || !cb) return;
    interObs = [[NSNotificationCenter defaultCenter] addObserverForName:AVAudioSessionInterruptionNotification
        object:[AVAudioSession sharedInstance]
        queue:nil
        usingBlock:^(NSNotification *note) {
            NSDictionary *info = note.userInfo;
            NSNumber *kind = info[AVAudioSessionInterruptionTypeKey];
            if (!kind) return;
            NSUInteger t = kind.unsignedIntegerValue;
            if (t == AVAudioSessionInterruptionTypeBegan) {
                dispatch_async(dispatch_get_main_queue(), ^{ cb(1, 0); });
            } else if (t == AVAudioSessionInterruptionTypeEnded) {
                NSUInteger opts = [info[AVAudioSessionInterruptionOptionKey] unsignedIntegerValue];
                int resume = (opts & AVAudioSessionInterruptionOptionShouldResume) != 0;
                dispatch_async(dispatch_get_main_queue(), ^{ cb(0, resume); });
            }
        }];
    routeObs = [[NSNotificationCenter defaultCenter] addObserverForName:AVAudioSessionRouteChangeNotification
        object:[AVAudioSession sharedInstance]
        queue:nil
        usingBlock:^(NSNotification *note) {
            NSNumber *reason = note.userInfo[AVAudioSessionRouteChangeReasonKey];
            if (reason && reason.unsignedIntegerValue == AVAudioSessionRouteChangeReasonOldDeviceUnavailable) {
                // Headphones / AirPods disconnected: pause cleanly so audio doesn't blast through speaker.
                dispatch_async(dispatch_get_main_queue(), ^{ cb(1, 0); });
            }
        }];
}

void hv_seek(void *h, int64_t ms) {
    if (hm_is(h)) return hm_seek(h, ms);
    HoloVideo *v = (__bridge HoloVideo *)h;
    v.ended = 0;
    [v.player seekToTime:CMTimeMake(ms < 0 ? 0 : ms, 1000) toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
    if (v.directLayer) [v markDirty:0];
}

void hv_speed(void *h, float speed) {
    if (hm_is(h)) return hm_speed(h, speed);
    HoloVideo *v = (__bridge HoloVideo *)h;
    v.player.defaultRate = speed;
    if (!v.paused && !v.ended) v.player.rate = speed;
}

void hv_volume(void *h, float vol) {
    if (hm_is(h)) return hm_volume(h, vol);
    HoloVideo *v = (__bridge HoloVideo *)h;
    // Match holo-player (wasapi.rs) and libmpv cubic perceptual volume taper so engine
    // failover never causes a loudness jump (e.g. 0.25 -> 0.0156 = -36 dB, not -12 dB).
    float c = vol < 0.0f ? 0.0f : (vol > 1.0f ? 1.0f : vol);
    v.player.volume = c * c * c;
}

static void describe(NSError *e, char *dst, size_t cap) {
    NSString *s = e.localizedDescription ?: @"The video can't be played";
    NSError *under = e.userInfo[NSUnderlyingErrorKey];
    // The system's own code words ("OSStatus error -12938") say nothing to a person: left out.
    if (under.localizedDescription.length && ![under.localizedDescription isEqualToString:s] && [under.localizedDescription rangeOfString:@"OSStatus"].location == NSNotFound) {
        s = [NSString stringWithFormat:@"%@ (%@)", s, under.localizedDescription];
    }
    strlcpy(dst, s.UTF8String, cap);
}

void hv_state(void *h, HvState *o) {
    if (hm_is(h)) return hm_state(h, o);
    HoloVideo *v = (__bridge HoloVideo *)h;
    memset(o, 0, sizeof(*o));
    AVPlayerItem *it = v.item;
    if (it.status == AVPlayerItemStatusFailed || v.player.status == AVPlayerStatusFailed) {
        o->failed = 1;
        describe(it.error ?: v.player.error, o->err, sizeof(o->err));
    }
    // AV1 on a chip with no AV1 decoder plays as black with no error: said plainly instead.
    if (!o->failed && it.status == AVPlayerItemStatusReadyToPlay && !VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1)) {
        for (AVPlayerItemTrack *tr in it.tracks) {
            if (![tr.assetTrack.mediaType isEqualToString:AVMediaTypeVideo]) continue;
            for (id fd in tr.assetTrack.formatDescriptions) {
                if (CMFormatDescriptionGetMediaSubType((__bridge CMFormatDescriptionRef)fd) == kCMVideoCodecType_AV1) {
                    o->failed = 1;
                    strlcpy(o->err, "This iPhone can't play AV1 video. Try another server or quality", sizeof(o->err));
                }
            }
        }
    }
    // Said only once playback is under way (3 s in, rate running): a stream's tracks are not all known at
    // the first frame. Present = an enabled sound track is being played.
    // While nothing has failed outright, the newest line of the system's error log is passed on (what a stream's
    // requests were answered with), so a stream that never starts can be told apart from a slow one.
    if (!o->failed) {
        AVPlayerItemErrorLogEvent *ev = it.errorLog.events.lastObject;
        if (ev) {
            NSString *u = ev.URI.lastPathComponent ?: @"";
            strlcpy(o->err, [NSString stringWithFormat:@"%ld %@ %@ (%@)", (long)ev.errorStatusCode, ev.errorDomain ?: @"", ev.errorComment ?: @"", u].UTF8String, sizeof(o->err));
        } else if (it.status != AVPlayerItemStatusReadyToPlay && o->pos_ms == 0) {
            strlcpy(o->err, [NSString stringWithFormat:@"not ready: item status %ld, waiting for %@", (long)it.status, v.player.reasonForWaitingToPlay ?: @"nothing"].UTF8String, sizeof(o->err));
        }
    }
    if (it.status == AVPlayerItemStatusReadyToPlay && it.tracks.count > 0 && v.player.rate > 0 && CMTimeGetSeconds(it.currentTime) > 3.0) {
        o->sound = 2;
        for (AVPlayerItemTrack *tr in it.tracks) {
            if (tr.enabled && [tr.assetTrack.mediaType isEqualToString:AVMediaTypeAudio]) o->sound = 1;
        }
    }
    CMTime t = it.currentTime;
    o->pos_ms = CMTIME_IS_NUMERIC(t) ? (int64_t)(CMTimeGetSeconds(t) * 1000.0) : 0;
    CMTime d = it.duration;
    o->dur_ms = CMTIME_IS_NUMERIC(d) && CMTimeGetSeconds(d) > 0 ? (int64_t)(CMTimeGetSeconds(d) * 1000.0) : 0;
    CGSize s = it.presentationSize;
    o->w = (int)s.width;
    o->h = (int)s.height;
    o->ended = v.ended;
    o->playing = !v.paused && !v.ended && !o->failed;
    o->buffering = !v.paused && !v.ended && !o->failed && (v.player.timeControlStatus == AVPlayerTimeControlStatusWaitingToPlayAtSpecifiedRate || it.status == AVPlayerItemStatusUnknown);
    if (v.directLayer) v.dirty = 0;
}

// Copies the newest picture, as RGBA, if there is a new one; 1 when it did. `cap` is the room in bytes.
int hv_frame(void *h, uint8_t *dst, size_t cap, int *w, int *hh) {
    if (hm_is(h)) return hm_frame(h, dst, cap, w, hh);
    HoloVideo *v = (__bridge HoloVideo *)h;
    if (!v.out) return 0;
    CMTime t = [v.out itemTimeForHostTime:CACurrentMediaTime()];
    if (![v.out hasNewPixelBufferForItemTime:t]) return 0;
    CVPixelBufferRef pb = [v.out copyPixelBufferForItemTime:t itemTimeForDisplay:NULL];
    if (!pb) return 0;
    CVPixelBufferLockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    size_t pw = CVPixelBufferGetWidth(pb), ph = CVPixelBufferGetHeight(pb), stride = CVPixelBufferGetBytesPerRow(pb);
    const uint8_t *src = CVPixelBufferGetBaseAddress(pb);
    int ok = 0;
    if (src && pw * ph * 4 <= cap) {
        for (size_t y = 0; y < ph; y++) {
            const uint8_t *s = src + y * stride;
            uint8_t *d = dst + y * pw * 4;
            for (size_t x = 0; x < pw; x++, s += 4, d += 4) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
        *w = (int)pw;
        *hh = (int)ph;
        ok = 1;
    }
    CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    CVPixelBufferRelease(pb);
    return ok;
}

// ---- Tracks inside the file or stream (sound and subtitles), as the player lists them ----
// Numbers handed out: sound 1000 + position, subtitles 2000 + position, in the group's option list.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
static AVMediaSelectionGroup *group_for(HoloVideo *v, AVMediaCharacteristic c) {
    return [v.item.asset mediaSelectionGroupForMediaCharacteristic:c];
}

static NSArray<AVMediaSelectionOption *> *options_of(AVMediaSelectionGroup *g, int legible) {
    if (!g) return @[];
    // Subtitles that only show the foreign words of a spoken line ("forced") are not offered as a choice.
    return legible ? [AVMediaSelectionGroup mediaSelectionOptionsFromArray:g.options withoutMediaCharacteristics:@[ AVMediaCharacteristicContainsOnlyForcedSubtitles ]] : g.options;
}

// JSON for the app: {"sub":id|null,"audio":id|null,"tracks":[{"id","kind","lang","label"}]}; "" until the player is ready.
int hv_tracks(void *h, char *dst, size_t cap) {
    HoloVideo *v = (__bridge HoloVideo *)h;
    if (v.item.status != AVPlayerItemStatusReadyToPlay) return 0;
    v.tracksDirty = 0;
    AVMediaSelectionGroup *ga = group_for(v, AVMediaCharacteristicAudible);
    AVMediaSelectionGroup *gs = group_for(v, AVMediaCharacteristicLegible);
    AVMediaSelection *cur = v.item.currentMediaSelection;
    NSMutableArray *tracks = [NSMutableArray array];
    id audio = [NSNull null], sub = [NSNull null];
    int i = 0;
    for (AVMediaSelectionOption *o in options_of(ga, 0)) {
        [tracks addObject:@{@"id" : @(1000 + i), @"kind" : @"audio", @"lang" : o.extendedLanguageTag ?: @"", @"label" : o.displayName ?: @""}];
        if (ga && [[cur selectedMediaOptionInMediaSelectionGroup:ga] isEqual:o]) audio = @(1000 + i);
        i++;
    }
    i = 0;
    for (AVMediaSelectionOption *o in options_of(gs, 1)) {
        [tracks addObject:@{@"id" : @(2000 + i), @"kind" : @"sub", @"lang" : o.extendedLanguageTag ?: @"", @"label" : o.displayName ?: @""}];
        if (gs && [[cur selectedMediaOptionInMediaSelectionGroup:gs] isEqual:o]) sub = @(2000 + i);
        i++;
    }
    NSData *d = [NSJSONSerialization dataWithJSONObject:@{@"sub" : sub, @"audio" : audio, @"tracks" : tracks} options:0 error:nil];
    if (!d) return 0;
    NSString *str = [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding];
    strlcpy(dst, str.UTF8String, cap);
    return 1;
}

// Chooses a track by the number hv_tracks gave; kind 0 = sound, 1 = subtitles; -1 turns the subtitles off.
void hv_select(void *h, int kind, int id) {
    HoloVideo *v = (__bridge HoloVideo *)h;
    AVMediaSelectionGroup *g = group_for(v, kind ? AVMediaCharacteristicLegible : AVMediaCharacteristicAudible);
    if (!g) return;
    if (id < 0) {
        if (kind) [v.item selectMediaOption:nil inMediaSelectionGroup:g];
        return;
    }
    NSArray *opts = options_of(g, kind);
    int idx = id - (kind ? 2000 : 1000);
    if (idx >= 0 && idx < (int)opts.count) [v.item selectMediaOption:opts[idx] inMediaSelectionGroup:g];
    if (kind) {
        v.cue = @"";
        v.cueChanged = 1;
    }
    if (v.directLayer) [v markDirty:1];
}
#pragma clang diagnostic pop

// The subtitle line on screen, when it changed since the last call: 1 and the text (empty when none).
int hv_cue(void *h, char *dst, size_t cap) {
    if (hm_is(h)) return hm_cue(h, dst, cap);
    HoloVideo *v = (__bridge HoloVideo *)h;
    if (!v.cueChanged) return 0;
    v.cueChanged = 0;
    strlcpy(dst, (v.cue ?: @"").UTF8String, cap);
    return 1;
}

int hv_take_tracks_dirty(void *h) {
    if (!h || hm_is(h)) return 0;
    HoloVideo *v = (__bridge HoloVideo *)h;
    return v.tracksDirty;
}
static UILabel *caption_label = nil;

static UIView *root_view(void) {
    for (UIScene *sc in UIApplication.sharedApplication.connectedScenes) {
        if (![sc isKindOfClass:[UIWindowScene class]]) continue;
        for (UIWindow *w in ((UIWindowScene *)sc).windows) {
            if (w.rootViewController.view) return w.rootViewController.view;
        }
    }
    return nil;
}

// Shows `text` with its bottom edge at `bottom` points from the top of the screen, as wide as `width`
// at most; empty text takes it away. Main thread only.
void hv_caption(const char *text, double bottom, double width) {
    NSString *t = [NSString stringWithUTF8String:text];
    if (!t.length) {
        caption_box.hidden = YES;
        return;
    }
    UIView *root = root_view();
    if (!root) return;
    if (!caption_box) {
        caption_box = [UIView new];
        caption_box.backgroundColor = [UIColor colorWithWhite:0 alpha:0.6];
        caption_box.layer.cornerRadius = 6;
        caption_box.userInteractionEnabled = NO;
        caption_box.accessibilityIdentifier = @"subtitle";
        caption_label = [UILabel new];
        caption_label.numberOfLines = 0;
        caption_label.textAlignment = NSTextAlignmentCenter;
        caption_label.textColor = [UIColor whiteColor];
        caption_label.font = [UIFont systemFontOfSize:17 weight:UIFontWeightSemibold];
        [caption_box addSubview:caption_label];
    }
    if (caption_box.superview != root) [root addSubview:caption_box];
    caption_label.text = t;
    CGFloat maxw = MAX(80, width - 32 - 16);
    CGSize sz = [caption_label sizeThatFits:CGSizeMake(maxw, CGFLOAT_MAX)];
    CGFloat w = MIN(sz.width, maxw) + 16, h = sz.height + 8;
    caption_label.frame = CGRectMake(8, 4, w - 16, sz.height);
    caption_box.frame = CGRectMake((width - w) / 2, bottom - h, w, h);
    caption_box.hidden = NO;
}
