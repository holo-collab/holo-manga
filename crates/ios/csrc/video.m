// The iPhone's video: AVPlayer (the phone's own video chip does the decoding) with the pictures
// taken out of it as BGRA frames for the app to draw itself, under its own controls. Every call
// is made on the main thread. C interface for video.rs.
#import <AVFoundation/AVFoundation.h>
#import <CoreVideo/CoreVideo.h>
#import <CoreMedia/CoreMedia.h>
#include <stdint.h>
#include <string.h>

typedef struct {
    int playing;    // asked to play (not paused by the person)
    int buffering;  // waiting for data
    int64_t pos_ms;
    int64_t dur_ms; // 0 until known
    int w, h;       // 0 until known
    int ended;
    int failed;
    char err[320];
} HvState;

@interface HoloVideo : NSObject
@property(strong) AVPlayer *player;
@property(strong) AVPlayerItem *item;
@property(strong) AVPlayerItemVideoOutput *out;
@property(assign) int ended;
@property(assign) int paused;
@property(strong) id endObs;
@end

@implementation HoloVideo
@end

void *hv_open(const char *url, const char *headers, int64_t resume_ms) {
    @autoreleasepool {
        NSString *u = [NSString stringWithUTF8String:url];
        NSURL *nsurl = [u hasPrefix:@"/"] ? [NSURL fileURLWithPath:u] : [NSURL URLWithString:u];
        if (!nsurl) return NULL;
        NSMutableDictionary *hdr = [NSMutableDictionary dictionary];
        for (NSString *line in [[NSString stringWithUTF8String:headers] componentsSeparatedByString:@"\n"]) {
            NSRange r = [line rangeOfString:@": "];
            if (r.location == NSNotFound || r.location == 0) continue;
            hdr[[line substringToIndex:r.location]] = [line substringFromIndex:r.location + 2];
        }
        NSDictionary *opts = hdr.count ? @{@"AVURLAssetHTTPHeaderFieldsKey" : hdr} : nil;
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:nsurl options:opts];
        HoloVideo *v = [HoloVideo new];
        v.item = [AVPlayerItem playerItemWithAsset:asset];
        NSDictionary *attrs = @{(id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_32BGRA)};
        v.out = [[AVPlayerItemVideoOutput alloc] initWithPixelBufferAttributes:attrs];
        [v.item addOutput:v.out];
        v.player = [AVPlayer playerWithPlayerItem:v.item];
        v.player.automaticallyWaitsToMinimizeStalling = YES;
        __weak HoloVideo *weak = v;
        v.endObs = [[NSNotificationCenter defaultCenter] addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:v.item queue:[NSOperationQueue mainQueue] usingBlock:^(NSNotification *n) {
            weak.ended = 1;
        }];
        // Sound plays with the silent switch on, as a video app's does.
        NSError *err = nil;
        [[AVAudioSession sharedInstance] setCategory:AVAudioSessionCategoryPlayback error:&err];
        [[AVAudioSession sharedInstance] setActive:YES error:&err];
        if (resume_ms > 0) {
            [v.player seekToTime:CMTimeMake(resume_ms, 1000) toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
        }
        [v.player play];
        return (void *)CFBridgingRetain(v);
    }
}

void hv_close(void *h) {
    if (!h) return;
    HoloVideo *v = (HoloVideo *)CFBridgingRelease(h);
    [v.player pause];
    if (v.endObs) [[NSNotificationCenter defaultCenter] removeObserver:v.endObs];
    [v.item removeOutput:v.out];
    [v.player replaceCurrentItemWithPlayerItem:nil];
    [[AVAudioSession sharedInstance] setActive:NO withOptions:AVAudioSessionSetActiveOptionNotifyOthersOnDeactivation error:nil];
}

void hv_play(void *h, int play) {
    HoloVideo *v = (__bridge HoloVideo *)h;
    v.paused = !play;
    if (play) {
        if (v.ended) {
            v.ended = 0;
            [v.player seekToTime:kCMTimeZero];
        }
        [v.player play];
    } else {
        [v.player pause];
    }
}

void hv_seek(void *h, int64_t ms) {
    HoloVideo *v = (__bridge HoloVideo *)h;
    v.ended = 0;
    [v.player seekToTime:CMTimeMake(ms < 0 ? 0 : ms, 1000) toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
}

void hv_speed(void *h, float speed) {
    HoloVideo *v = (__bridge HoloVideo *)h;
    v.player.defaultRate = speed;
    if (!v.paused && !v.ended) v.player.rate = speed;
}

void hv_volume(void *h, float vol) {
    HoloVideo *v = (__bridge HoloVideo *)h;
    v.player.volume = vol;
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
    HoloVideo *v = (__bridge HoloVideo *)h;
    memset(o, 0, sizeof(*o));
    AVPlayerItem *it = v.item;
    if (it.status == AVPlayerItemStatusFailed || v.player.status == AVPlayerStatusFailed) {
        o->failed = 1;
        describe(it.error ?: v.player.error, o->err, sizeof(o->err));
    }
    CMTime t = it.currentTime;
    o->pos_ms = CMTIME_IS_NUMERIC(t) ? (int64_t)(CMTimeGetSeconds(t) * 1000.0) : 0;
    CMTime d = it.duration;
    o->dur_ms = CMTIME_IS_NUMERIC(d) && CMTimeGetSeconds(d) > 0 ? (int64_t)(CMTimeGetSeconds(d) * 1000.0) : 0;
    CGSize s = it.presentationSize;
    o->w = (int)s.width;
    o->h = (int)s.height;
    o->ended = v.ended;
    o->playing = !v.paused && !v.ended;
    o->buffering = !v.paused && !v.ended && !o->failed && (v.player.timeControlStatus == AVPlayerTimeControlStatusWaitingToPlayAtSpecifiedRate || it.status == AVPlayerItemStatusUnknown);
}

// Copies the newest picture, as RGBA, if there is a new one; 1 when it did. `cap` is the room in bytes.
int hv_frame(void *h, uint8_t *dst, size_t cap, int *w, int *hh) {
    HoloVideo *v = (__bridge HoloVideo *)h;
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
