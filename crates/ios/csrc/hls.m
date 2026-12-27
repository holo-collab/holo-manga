// Saving a stream made of pieces (HLS) for offline viewing with the system's own downloader
// (AVAssetDownloadURLSession): it runs in the background session, survives the app being closed,
// and keeps the pieces in a package the system manages. The source's headers go with the asset.
// Calls may come from any thread; they run on the main thread, where the system's answers arrive too. Tasks are told apart by the episode's number.
#import <AVFoundation/AVFoundation.h>
#include <string.h>
#include <stdint.h>

@interface HoloHls : NSObject <AVAssetDownloadDelegate>
@property(strong) AVAssetDownloadURLSession *session;
// Per-header-set sessions using public NSURLSessionConfiguration.HTTPAdditionalHeaders.
@property(strong) NSMutableDictionary<NSString *, AVAssetDownloadURLSession *> *headerSessions;
// episode number -> {task, pct, bytes, done, err, rel, info}
@property(strong) NSMutableDictionary<NSNumber *, NSMutableDictionary *> *st;
@end

static HoloHls *hls = nil;
static void (^g_events_block)(void) = nil;
static BOOL g_events_done = NO;

@implementation HoloHls
- (NSMutableDictionary *)entry:(NSURLSessionTask *)t {
    NSNumber *k = @([[t.taskDescription componentsSeparatedByString:@"\n"].firstObject longLongValue]);
    NSMutableDictionary *e = self.st[k];
    if (!e) {
        e = [NSMutableDictionary dictionary];
        e[@"info"] = [t.taskDescription componentsSeparatedByString:@"\n"].count > 1 ? [t.taskDescription substringFromIndex:[t.taskDescription rangeOfString:@"\n"].location + 1] : @"";
        self.st[k] = e;
    }
    e[@"task"] = t;
    return e;
}

- (void)URLSession:(NSURLSession *)s assetDownloadTask:(AVAssetDownloadTask *)t didLoadTimeRange:(CMTimeRange)loaded totalTimeRangesLoaded:(NSArray<NSValue *> *)ranges timeRangeExpectedToLoad:(CMTimeRange)expected {
    double got = 0, want = CMTimeGetSeconds(expected.duration);
    for (NSValue *v in ranges) got += CMTimeGetSeconds(v.CMTimeRangeValue.duration);
    NSMutableDictionary *e = [self entry:t];
    e[@"pct"] = @(want > 0 ? MIN(1.0, got / want) : 0.0);
    e[@"bytes"] = @(t.countOfBytesReceived);
}

- (void)URLSession:(NSURLSession *)s assetDownloadTask:(AVAssetDownloadTask *)t didFinishDownloadingToURL:(NSURL *)loc {
    // Kept relative to the home folder: the app's container moves when it is updated.
    NSString *home = NSHomeDirectory();
    NSString *p = loc.path;
    NSString *rel = p;
    NSRange r = [p rangeOfString:@"/Data/Application/"];
    if ([p hasPrefix:home]) {
        rel = [p substringFromIndex:home.length + 1];
    } else if (r.location != NSNotFound) {
        // Reached through another spelling of the same folder (the system gives "/.nofollow/private/var/...").
        NSString *tail = [p substringFromIndex:NSMaxRange(r)];
        NSRange slash = [tail rangeOfString:@"/"];
        if (slash.location != NSNotFound) rel = [tail substringFromIndex:slash.location + 1];
    }
    [self entry:t][@"rel"] = rel;
}

// The system has handed over everything that happened while the app was closed.
- (void)URLSessionDidFinishEventsForBackgroundURLSession:(NSURLSession *)session {
    g_events_done = YES;
}

- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t didCompleteWithError:(NSError *)err {
    NSMutableDictionary *e = [self entry:t];
    if (err && err.code != NSURLErrorCancelled) {
        NSError *u = err.userInfo[NSUnderlyingErrorKey];
        e[@"err"] = [NSString stringWithFormat:@"%@ [%@ %ld%@]", err.localizedDescription ?: @"The download failed", err.domain, (long)err.code, u ? [NSString stringWithFormat:@" / %@ %ld", u.domain, (long)u.code] : @""];
    }
    else if (err) e[@"err"] = @"Cancelled";
    else e[@"pct"] = @1.0;
    e[@"done"] = @YES;
}
@end

static dispatch_queue_t g_hls_q = nil;
static NSOperationQueue *g_hls_op_q = nil;
static const void *kHlsQueueKey = &kHlsQueueKey;

static void init_hls_queues(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        g_hls_q = dispatch_queue_create("holo.hls.queue", attr);
        dispatch_queue_set_specific(g_hls_q, kHlsQueueKey, (void *)1, NULL);
        g_hls_op_q = [NSOperationQueue new];
        g_hls_op_q.qualityOfService = NSQualityOfServiceUtility;
        g_hls_op_q.maxConcurrentOperationCount = 1;
        g_hls_op_q.underlyingQueue = g_hls_q;
    });
}

static void on_hls(void (^b)(void)) {
    init_hls_queues();
    if (dispatch_get_specific(kHlsQueueKey)) b(); else dispatch_sync(g_hls_q, b);
}

static void ensure(void) {
    init_hls_queues();
    if (hls) return;
    hls = [HoloHls new];
    hls.st = [NSMutableDictionary dictionary];
    hls.headerSessions = [NSMutableDictionary dictionary];
    NSURLSessionConfiguration *c = [NSURLSessionConfiguration backgroundSessionConfigurationWithIdentifier:[NSBundle.mainBundle.bundleIdentifier stringByAppendingString:@".hls"]];
    c.sessionSendsLaunchEvents = YES;
    hls.session = [AVAssetDownloadURLSession sessionWithConfiguration:c assetDownloadDelegate:hls delegateQueue:g_hls_op_q];
    // Downloads that went on while the app was closed come back with their numbers.
    [hls.session getAllTasksWithCompletionHandler:^(NSArray<__kindof NSURLSessionTask *> *tasks) {
        dispatch_async(g_hls_q, ^{
            for (NSURLSessionTask *t in tasks) {
                NSMutableDictionary *e = [hls entry:t];
                if (!e[@"pct"]) e[@"pct"] = @0.0;
            }
        });
    }];
}

static uint64_t fnv1a_64(const char *s) {
    uint64_t h = 14695981039346656037ULL;
    if (!s) return h;
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        h ^= (uint64_t)(*p);
        h *= 1099511628211ULL;
    }
    return h;
}

static AVAssetDownloadURLSession *session_for_headers(NSDictionary *hdr, const char *raw_headers) {
    if (!hdr.count) return hls.session;
    NSString *key = [NSString stringWithFormat:@"%016llx", (unsigned long long)fnv1a_64(raw_headers)];
    AVAssetDownloadURLSession *existing = hls.headerSessions[key];
    if (existing) return existing;
    NSString *ident = [NSString stringWithFormat:@"%@.hls.%@", NSBundle.mainBundle.bundleIdentifier ?: @"app.holocollab.manga", key];
    NSURLSessionConfiguration *c = [NSURLSessionConfiguration backgroundSessionConfigurationWithIdentifier:ident];
    c.sessionSendsLaunchEvents = YES;
    c.HTTPAdditionalHeaders = hdr;
    AVAssetDownloadURLSession *s = [AVAssetDownloadURLSession sessionWithConfiguration:c assetDownloadDelegate:hls delegateQueue:g_hls_op_q];
    if (s) hls.headerSessions[key] = s;
    return s ?: hls.session;
}

// Starts saving `url` as episode `n`; `headers` are "Name: value" lines; `info` is the app's own note about it (kept with the task).
static int start_main(int64_t n, const char *url, const char *headers, const char *title, const char *info, int64_t min_bps) {
    ensure();
    if (!NSClassFromString(@"AVAssetDownloadURLSession")) return -4;
    if (!hls.session) return -3;
    NSURL *u = [NSURL URLWithString:[NSString stringWithUTF8String:url]];
    if (!u) return -1;
    NSMutableDictionary *hdr = [NSMutableDictionary dictionary];
    for (NSString *line in [[NSString stringWithUTF8String:headers] componentsSeparatedByString:@"\n"]) {
        NSRange r = [line rangeOfString:@": "];
        if (r.location == NSNotFound || r.location == 0) continue;
        hdr[[line substringToIndex:r.location]] = [line substringFromIndex:r.location + 2];
    }
    AVAssetDownloadURLSession *sess = session_for_headers(hdr, headers);
    AVURLAsset *a = [AVURLAsset URLAssetWithURL:u options:nil];
    AVAssetDownloadTask *t = [sess assetDownloadTaskWithURLAsset:a assetTitle:[NSString stringWithUTF8String:title] assetArtworkData:nil options:min_bps > 0 ? @{AVAssetDownloadTaskMinimumRequiredMediaBitrateKey : @(min_bps)} : nil];
    if (!t) return -2;
    t.taskDescription = [NSString stringWithFormat:@"%lld\n%s", n, info];
    hls.st[@(n)] = [NSMutableDictionary dictionaryWithDictionary:@{@"task" : t, @"pct" : @0.0, @"info" : [NSString stringWithUTF8String:info]}];
    [t resume];
    return 1;
}

int hs_start(int64_t n, const char *url, const char *headers, const char *title, const char *info, int64_t min_bps) {
    __block int r = 0;
    on_hls(^{ r = start_main(n, url, headers, title, info, min_bps); });
    return r;
}

// All the episodes the downloader knows, as JSON: [{"n","pct","bytes","done","err","rel","info"}].
static int list_main(char *dst, size_t cap) {
    ensure();
    NSMutableArray *out = [NSMutableArray array];
    for (NSNumber *k in hls.st) {
        NSMutableDictionary *e = hls.st[k];
        // The system's own count of what is saved, asked directly as well as through the delegate.
        AVAssetDownloadTask *dt = [e[@"task"] isKindOfClass:[AVAssetDownloadTask class]] ? e[@"task"] : nil;
        if (dt && ![e[@"done"] boolValue]) {
            double got = 0;
            for (NSValue *v in dt.loadedTimeRanges) got += CMTimeGetSeconds(v.CMTimeRangeValue.duration);
            double total = CMTimeGetSeconds(dt.URLAsset.duration);
            if (got > 0 && total > 0 && isfinite(total)) e[@"pct"] = @(MIN(1.0, got / total));
            e[@"secs"] = @(got);
            e[@"bytes"] = @(MAX([e[@"bytes"] longLongValue], dt.countOfBytesReceived));
        }
        [out addObject:@{@"n" : k, @"pct" : e[@"pct"] ?: @0, @"bytes" : e[@"bytes"] ?: @0, @"secs" : e[@"secs"] ?: @0, @"done" : e[@"done"] ?: @NO, @"err" : e[@"err"] ?: @"", @"rel" : e[@"rel"] ?: @"", @"info" : e[@"info"] ?: @""}];
    }
    NSData *d = [NSJSONSerialization dataWithJSONObject:out options:0 error:nil];
    NSString *s = d ? [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding] : @"[]";
    strlcpy(dst, s.UTF8String, cap);
    return 1;
}

int hs_list(char *dst, size_t cap) {
    __block int r = 0;
    on_hls(^{ r = list_main(dst, cap); });
    return r;
}

// 0 pause, 1 resume, 2 cancel
static void control_main(int64_t n, int what) {
    ensure();
    NSURLSessionTask *t = hls.st[@(n)][@"task"];
    if (!t) return;
    if (what == 0) [t suspend];
    else if (what == 1) [t resume];
    else [t cancel];
}

void hs_control(int64_t n, int what) {
    on_hls(^{ control_main(n, what); });
}

// Forgets a finished episode's record.
void hs_forget(int64_t n) {
    on_hls(^{ ensure(); [hls.st removeObjectForKey:@(n)]; });
}

// The path of a saved package under the home folder (for the player), or "" when it is not there.
int hs_home(char *dst, size_t cap) {
    strlcpy(dst, NSHomeDirectory().UTF8String, cap);
    return 1;
}

// The system relaunched the app for the background session: keep its completion block, make the session
// (which delivers what happened while the app was closed).
void hs_handle_events(void *block) {
    on_hls(^{
        g_events_block = (__bridge void (^)(void))block;
        g_events_block = [g_events_block copy];
        g_events_done = NO;
        ensure();
    });
}

// 1 when a relaunch is being served and the system has finished handing over.
int hs_events_ready(void) {
    __block int r = 0;
    on_hls(^{ r = (g_events_block != nil && g_events_done) ? 1 : 0; });
    return r;
}

// 1 when a relaunch is being served at all.
int hs_events_waiting(void) {
    __block int r = 0;
    on_hls(^{ r = g_events_block != nil ? 1 : 0; });
    return r;
}

// Tells the system the app has taken everything in (it may suspend the app now).
void hs_events_finish(void) {
    __block void (^b)(void) = nil;
    on_hls(^{
        b = g_events_block;
        g_events_block = nil;
    });
    if (b) dispatch_async(dispatch_get_main_queue(), b);
}
