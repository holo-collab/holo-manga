// The phone's own network stack (NSURLSession) for an extension's request to a site the person has passed a
// browser check for: a pass earned in the phone's web view carries over to Apple's own client, not to another
// one. Nothing here changes how the client talks (no header order, no TLS settings); it is Apple's client as it
// comes. Redirects are not followed (the module sees each answer), an error status is an answer, the body is
// capped, and the connection goes through the app's loopback lookup proxy when the secure lookup is on.
// Called from a worker thread; waits for the answer.
#import <Foundation/Foundation.h>
#include <stdint.h>
#include <float.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    int status;
    char *headers; // "name\nvalue\n" pairs
    uint8_t *body;
    size_t body_len;
    void *handle; // keeps the body alive until hn_free (one copy only, made by the caller)
    char *error;
} hn_result;

@interface HoloNetTask : NSObject
@property(strong) NSMutableData *data;
@property(assign) size_t maxBody;
@property(assign) BOOL tooBig;
@property(strong) NSHTTPURLResponse *response;
@property(strong) NSError *error;
@property(strong) dispatch_semaphore_t done;
@end

@implementation HoloNetTask
@end

@interface HoloNet : NSObject <NSURLSessionDataDelegate>
@property(strong) NSMutableDictionary<NSNumber *, HoloNetTask *> *tasks;
@end

@implementation HoloNet
- (instancetype)init {
    self = [super init];
    if (self) _tasks = [NSMutableDictionary new];
    return self;
}
- (void)registerTask:(HoloNetTask *)state forIdentifier:(NSUInteger)tid {
    @synchronized(self.tasks) { self.tasks[@(tid)] = state; }
}
- (HoloNetTask *)taskFor:(NSURLSessionTask *)t {
    @synchronized(self.tasks) { return self.tasks[@(t.taskIdentifier)]; }
}
- (HoloNetTask *)takeTaskFor:(NSURLSessionTask *)t {
    NSNumber *k = @(t.taskIdentifier);
    @synchronized(self.tasks) {
        HoloNetTask *s = self.tasks[k];
        if (s) [self.tasks removeObjectForKey:k];
        return s;
    }
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t willPerformHTTPRedirection:(NSHTTPURLResponse *)r newRequest:(NSURLRequest *)n completionHandler:(void (^)(NSURLRequest *))h {
    h(nil); // the 3xx answer itself is the answer
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveResponse:(NSURLResponse *)r completionHandler:(void (^)(NSURLSessionResponseDisposition))h {
    HoloNetTask *st = [self taskFor:t];
    if (!st) { h(NSURLSessionResponseCancel); return; }
    st.response = [r isKindOfClass:[NSHTTPURLResponse class]] ? (NSHTTPURLResponse *)r : nil;
    h(NSURLSessionResponseAllow);
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveData:(NSData *)d {
    HoloNetTask *st = [self taskFor:t];
    if (!st) { [t cancel]; return; }
    if (st.data.length + d.length > st.maxBody) {
        st.tooBig = YES;
        [t cancel];
        return;
    }
    [st.data appendData:d];
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t didCompleteWithError:(NSError *)e {
    HoloNetTask *st = [self takeTaskFor:t];
    if (!st) return;
    st.error = e;
    dispatch_semaphore_signal(st.done);
}
@end

static NSLock *g_send_lock = nil;
static NSMutableDictionary<NSNumber *, NSURLSession *> *g_send_sessions = nil;
static NSMutableDictionary<NSNumber *, HoloNet *> *g_send_delegates = nil;

static NSLock *g_stream_lock = nil;
static NSMutableDictionary<NSNumber *, NSURLSession *> *g_stream_sessions = nil;
static NSMutableDictionary<NSNumber *, id> *g_stream_muxes = nil;

static void init_send_pool(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        g_send_lock = [NSLock new];
        g_send_sessions = [NSMutableDictionary new];
        g_send_delegates = [NSMutableDictionary new];
    });
}

static void init_stream_pool(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        g_stream_lock = [NSLock new];
        g_stream_sessions = [NSMutableDictionary new];
        g_stream_muxes = [NSMutableDictionary new];
    });
}

// Invalidates all pooled HTTP/2 sessions (both short send and pull stream pools) after iOS
// background suspension so any zombie kernel-reclaimed sockets immediately unblock with
// NSURLErrorCancelled instead of stalling for 20-60s waiting on dead TCP connections.
void hn_reset_sessions(void) {
    init_send_pool();
    init_stream_pool();
    NSMutableArray<NSURLSession *> *to_cancel = [NSMutableArray new];
    [g_send_lock lock];
    if (g_send_sessions.count > 0) {
        [to_cancel addObjectsFromArray:g_send_sessions.allValues];
        [g_send_sessions removeAllObjects];
        [g_send_delegates removeAllObjects];
    }
    [g_send_lock unlock];
    [g_stream_lock lock];
    if (g_stream_sessions.count > 0) {
        [to_cancel addObjectsFromArray:g_stream_sessions.allValues];
        [g_stream_sessions removeAllObjects];
        [g_stream_muxes removeAllObjects];
    }
    [g_stream_lock unlock];
    for (NSURLSession *s in to_cancel) {
        [s invalidateAndCancel];
    }
}

static NSURLSession *shared_send_session(int proxy_port, HoloNet **delegate_out) {
    init_send_pool();
    NSNumber *key = @(proxy_port > 0 ? proxy_port : 0);
    [g_send_lock lock];
    NSURLSession *s = g_send_sessions[key];
    HoloNet *d = g_send_delegates[key];
    if (!s || !d) {
        if (g_send_sessions.count >= 4) {
            for (NSNumber *oldKey in g_send_sessions.allKeys) {
                if (![oldKey isEqual:@0]) {
                    [g_send_sessions[oldKey] finishTasksAndInvalidate];
                    [g_send_sessions removeObjectForKey:oldKey];
                    [g_send_delegates removeObjectForKey:oldKey];
                    break;
                }
            }
        }
        NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        cfg.HTTPShouldSetCookies = NO;
        cfg.HTTPCookieAcceptPolicy = NSHTTPCookieAcceptPolicyNever;
        cfg.HTTPMaximumConnectionsPerHost = 12;
        cfg.timeoutIntervalForRequest = 30;
        cfg.timeoutIntervalForResource = 60;
        cfg.URLCache = nil;
        if (proxy_port > 0) {
            // The lookup proxy on the loopback (it handles CONNECT, so only secure addresses use it; a plain http address is looked up by the system).
            cfg.connectionProxyDictionary = @{@"HTTPSEnable" : @1, @"HTTPSProxy" : @"127.0.0.1", @"HTTPSPort" : @(proxy_port)};
        }
        d = [HoloNet new];
        NSOperationQueue *q = [NSOperationQueue new];
        q.qualityOfService = NSQualityOfServiceUtility;
        q.maxConcurrentOperationCount = 2;
        s = [NSURLSession sessionWithConfiguration:cfg delegate:d delegateQueue:q];
        g_send_sessions[key] = s;
        g_send_delegates[key] = d;
    }
    [g_send_lock unlock];
    *delegate_out = d;
    return s;
}

static char *dupstr(NSString *s) {
    const char *u = s.UTF8String ?: "";
    char *c = malloc(strlen(u) + 1);
    strcpy(c, u);
    return c;
}

void hn_send(const char *method, const char *url, const char *hdrs, const uint8_t *body, size_t blen, int timeout_s, size_t max_body, int proxy_port, hn_result *out) {
    memset(out, 0, sizeof(*out));
    @autoreleasepool {
        NSURL *u = [NSURL URLWithString:[NSString stringWithUTF8String:url]];
        if (!u) {
            out->error = dupstr(@"bad address");
            return;
        }
        NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:u];
        req.HTTPMethod = [NSString stringWithUTF8String:method];
        req.HTTPShouldHandleCookies = NO; // the cookie line the app builds from the web view's cookies is sent as it is
        req.timeoutInterval = timeout_s;
        NSArray<NSString *> *parts = [[NSString stringWithUTF8String:hdrs] componentsSeparatedByString:@"\n"];
        for (NSUInteger i = 0; i + 1 < parts.count; i += 2) {
            if (parts[i].length) [req setValue:parts[i + 1] forHTTPHeaderField:parts[i]];
        }
        if (blen > 0) req.HTTPBody = [NSData dataWithBytes:body length:blen];
        HoloNet *delegate = nil;
        NSURLSession *s = shared_send_session(proxy_port, &delegate);
        HoloNetTask *h = [HoloNetTask new];
        h.data = [NSMutableData data];
        h.maxBody = max_body;
        h.done = dispatch_semaphore_create(0);
        NSURLSessionDataTask *t = [s dataTaskWithRequest:req];
        [delegate registerTask:h forIdentifier:t.taskIdentifier];
        [t resume];
        // Use wall-clock time so time spent suspended by iOS immediately expires dead pre-suspend
        // requests instead of blocking for another full timeout interval after resume.
        if (dispatch_semaphore_wait(h.done, dispatch_walltime(NULL, (int64_t)(timeout_s + 2) * NSEC_PER_SEC)) != 0) {
            [delegate takeTaskFor:t];
            [t cancel];
            out->error = dupstr(@"timed out");
            return;
        }
        if (h.tooBig) {
            out->error = dupstr(@"the answer is too large");
            return;
        }
        if (h.error || !h.response) {
            out->error = dupstr(h.error ? [NSString stringWithFormat:@"%@ %ld: %@", h.error.domain, (long)h.error.code, h.error.localizedDescription] : @"no answer");
            return;
        }
        out->status = (int)h.response.statusCode;
        NSMutableString *hs = [NSMutableString string];
        [h.response.allHeaderFields enumerateKeysAndObjectsUsingBlock:^(id k, id v, BOOL *stop) {
            NSString *vs = [[NSString stringWithFormat:@"%@", v] stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
            [hs appendFormat:@"%@\n%@\n", k, [vs stringByReplacingOccurrencesOfString:@"\r" withString:@" "]];
        }];
        out->headers = dupstr(hs);
        if (![req.HTTPMethod isEqualToString:@"HEAD"] && h.data.length) {
            out->handle = (void *)CFBridgingRetain(h.data);
            out->body = (uint8_t *)h.data.bytes;
            out->body_len = h.data.length;
        }
    }
}

void hn_free(hn_result *r) {
    free(r->headers);
    if (r->handle) CFRelease(r->handle);
    free(r->error);
}

// A pull stream multiplexed onto a shared pooled NSURLSession per proxy port:
// delegate callbacks never block (preserving strict serial ordering on the delegate queue)
// and apply 256 KiB / 512 KiB high/low-water backpressure via [task suspend]/[task resume].
@class HoloStreamMux;

@interface HoloStream : NSObject
@property(strong) NSCondition *condition;
@property(strong) NSMutableArray<NSData *> *chunks;
@property(assign) NSUInteger offset;
@property(assign) NSUInteger bufferedBytes;
@property(assign) BOOL suspended;
@property(assign) uint64_t received;
@property(assign) uint64_t limit;
@property(assign) BOOL closed;
@property(assign) BOOL complete;
@property(strong) NSString *failure;
@property(strong) NSHTTPURLResponse *response;
@property(weak) HoloStreamMux *mux;
@property(strong) NSURLSessionDataTask *task;
@property(assign) NSUInteger taskId;
@property(assign) int timeout;
@end

@implementation HoloStream
@end

@interface HoloStreamMux : NSObject <NSURLSessionDataDelegate>
@property(strong) NSMutableDictionary<NSNumber *, HoloStream *> *streams;
@end

@implementation HoloStreamMux
- (instancetype)init {
    self = [super init];
    if (self) _streams = [NSMutableDictionary new];
    return self;
}
- (void)registerStream:(HoloStream *)st forIdentifier:(NSUInteger)tid {
    @synchronized(self.streams) { self.streams[@(tid)] = st; }
}
- (HoloStream *)streamFor:(NSURLSessionTask *)t {
    @synchronized(self.streams) { return self.streams[@(t.taskIdentifier)]; }
}
- (HoloStream *)takeStreamForIdentifier:(NSUInteger)tid {
    NSNumber *k = @(tid);
    @synchronized(self.streams) {
        HoloStream *s = self.streams[k];
        if (s) [self.streams removeObjectForKey:k];
        return s;
    }
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t willPerformHTTPRedirection:(NSHTTPURLResponse *)r newRequest:(NSURLRequest *)n completionHandler:(void (^)(NSURLRequest *))h {
    h(nil);
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveResponse:(NSURLResponse *)r completionHandler:(void (^)(NSURLSessionResponseDisposition))h {
    HoloStream *st = [self streamFor:t];
    if (!st) { h(NSURLSessionResponseCancel); return; }
    [st.condition lock];
    st.response = [r isKindOfClass:[NSHTTPURLResponse class]] ? (NSHTTPURLResponse *)r : nil;
    if (!st.response) st.failure = @"no answer";
    [st.condition broadcast];
    BOOL stop = st.closed || !st.response;
    [st.condition unlock];
    h(stop ? NSURLSessionResponseCancel : NSURLSessionResponseAllow);
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveData:(NSData *)d {
    HoloStream *st = [self streamFor:t];
    if (!st) { [t cancel]; return; }
    BOOL shouldCancel = NO;
    BOOL shouldSuspend = NO;
    [st.condition lock];
    if (st.closed) {
        shouldCancel = YES;
    } else if ((uint64_t)d.length > st.limit - st.received) {
        st.failure = @"the answer is too large";
        shouldCancel = YES;
        [st.condition broadcast];
    } else if (d.length > 0) {
        st.received += d.length;
        [st.chunks addObject:d];
        st.bufferedBytes += d.length;
        if (!st.suspended && st.bufferedBytes >= (512 * 1024)) {
            st.suspended = YES;
            shouldSuspend = YES;
        }
        [st.condition broadcast];
    }
    [st.condition unlock];
    if (shouldCancel) [t cancel];
    else if (shouldSuspend) [t suspend];
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t didCompleteWithError:(NSError *)e {
    HoloStream *st = [self takeStreamForIdentifier:t.taskIdentifier];
    if (!st) return;
    [st.condition lock];
    if (e && !st.failure && !st.closed) {
        st.failure = [NSString stringWithFormat:@"%@ %ld: %@", e.domain, (long)e.code, e.localizedDescription];
    }
    st.complete = YES;
    st.task = nil;
    [st.condition broadcast];
    [st.condition unlock];
}
@end

static NSURLSession *shared_stream_session(int proxy_port, HoloStreamMux **mux_out) {
    init_stream_pool();
    NSNumber *key = @(proxy_port > 0 ? proxy_port : 0);
    [g_stream_lock lock];
    NSURLSession *s = g_stream_sessions[key];
    HoloStreamMux *m = (HoloStreamMux *)g_stream_muxes[key];
    if (!s || !m) {
        if (g_stream_sessions.count >= 4) {
            for (NSNumber *oldKey in g_stream_sessions.allKeys) {
                if (![oldKey isEqual:@0]) {
                    [g_stream_sessions[oldKey] finishTasksAndInvalidate];
                    [g_stream_sessions removeObjectForKey:oldKey];
                    [g_stream_muxes removeObjectForKey:oldKey];
                    break;
                }
            }
        }
        NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        cfg.HTTPShouldSetCookies = NO;
        cfg.HTTPCookieAcceptPolicy = NSHTTPCookieAcceptPolicyNever;
        cfg.HTTPMaximumConnectionsPerHost = 12;
        cfg.timeoutIntervalForRequest = 60;
        cfg.timeoutIntervalForResource = DBL_MAX;
        cfg.URLCache = nil;
        if (proxy_port > 0) {
            cfg.connectionProxyDictionary = @{@"HTTPSEnable" : @1, @"HTTPSProxy" : @"127.0.0.1", @"HTTPSPort" : @(proxy_port)};
        }
        m = [HoloStreamMux new];
        NSOperationQueue *q = [NSOperationQueue new];
        q.qualityOfService = NSQualityOfServiceUtility;
        q.maxConcurrentOperationCount = 1;
        s = [NSURLSession sessionWithConfiguration:cfg delegate:m delegateQueue:q];
        g_stream_sessions[key] = s;
        g_stream_muxes[key] = m;
    }
    [g_stream_lock unlock];
    *mux_out = m;
    return s;
}

void *hn_stream_open(const char *url, const char *hdrs, int timeout_s, uint64_t limit, int proxy_port, hn_result *out) {
    memset(out, 0, sizeof(*out));
    @autoreleasepool {
        NSURL *u = [NSURL URLWithString:[NSString stringWithUTF8String:url]];
        if (!u) { out->error = dupstr(@"bad address"); return NULL; }
        NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:u];
        req.HTTPShouldHandleCookies = NO;
        req.timeoutInterval = timeout_s;
        NSArray<NSString *> *parts = [[NSString stringWithUTF8String:hdrs] componentsSeparatedByString:@"\n"];
        for (NSUInteger i = 0; i + 1 < parts.count; i += 2) {
            if (parts[i].length) [req setValue:parts[i + 1] forHTTPHeaderField:parts[i]];
        }
        HoloStreamMux *mux = nil;
        NSURLSession *sess = shared_stream_session(proxy_port, &mux);
        HoloStream *h = [HoloStream new];
        h.condition = [NSCondition new];
        h.chunks = [NSMutableArray new];
        h.limit = limit;
        h.timeout = timeout_s;
        h.mux = mux;
        NSURLSessionDataTask *task = [sess dataTaskWithRequest:req];
        h.task = task;
        h.taskId = task.taskIdentifier;
        [mux registerStream:h forIdentifier:task.taskIdentifier];
        [h.condition lock];
        [task resume];
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:timeout_s];
        while (!h.response && !h.failure && !h.complete) {
            if (![h.condition waitUntilDate:deadline]) { h.failure = @"timed out"; break; }
        }
        if (h.failure || !h.response) {
            out->error = dupstr(h.failure ?: @"no answer");
            h.closed = YES;
            [h.condition broadcast];
            [h.condition unlock];
            [mux takeStreamForIdentifier:h.taskId];
            [task cancel];
            return NULL;
        }
        out->status = (int)h.response.statusCode;
        NSMutableString *hs = [NSMutableString string];
        [h.response.allHeaderFields enumerateKeysAndObjectsUsingBlock:^(id k, id v, BOOL *stop) {
            NSString *vs = [[NSString stringWithFormat:@"%@", v] stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
            [hs appendFormat:@"%@\n%@\n", k, [vs stringByReplacingOccurrencesOfString:@"\r" withString:@" "]];
        }];
        out->headers = dupstr(hs);
        [h.condition unlock];
        return (void *)CFBridgingRetain(h);
    }
}

// Returns a piece, EOF, or an owned plain error. No pointer into a delegate's buffer escapes.
intptr_t hn_stream_read(void *handle, uint8_t *dst, size_t cap, char **error) {
    @autoreleasepool {
        HoloStream *h = (__bridge HoloStream *)handle;
        *error = NULL;
        if (!cap) return 0;
        NSURLSessionDataTask *toResume = nil;
        [h.condition lock];
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:h.timeout];
        while (h.chunks.count == 0 && !h.failure && !h.complete && !h.closed) {
            if (![h.condition waitUntilDate:deadline]) { h.failure = @"timed out"; break; }
        }
        intptr_t n = 0;
        if (h.chunks.count > 0) {
            NSData *head = h.chunks[0];
            n = (intptr_t)MIN(cap, head.length - h.offset);
            memcpy(dst, (const uint8_t *)head.bytes + h.offset, (size_t)n);
            h.offset += (NSUInteger)n;
            h.bufferedBytes = (h.bufferedBytes >= (NSUInteger)n) ? (h.bufferedBytes - (NSUInteger)n) : 0;
            if (h.offset >= head.length) {
                [h.chunks removeObjectAtIndex:0];
                h.offset = 0;
            }
            if (h.suspended && h.bufferedBytes < (256 * 1024) && !h.closed && !h.complete && h.task) {
                h.suspended = NO;
                toResume = h.task;
            }
        } else if (h.failure) {
            *error = dupstr(h.failure);
            n = -1;
        }
        [h.condition unlock];
        if (toResume) [toResume resume];
        return n;
    }
}

void hn_stream_close(void *handle) {
    @autoreleasepool {
        HoloStream *h = (__bridge HoloStream *)handle;
        NSURLSessionDataTask *task = nil;
        HoloStreamMux *mux = nil;
        NSUInteger tid = 0;
        [h.condition lock];
        h.closed = YES;
        [h.chunks removeAllObjects];
        h.bufferedBytes = 0;
        task = h.task;
        h.task = nil;
        mux = h.mux;
        tid = h.taskId;
        [h.condition broadcast];
        [h.condition unlock];
        if (mux) [mux takeStreamForIdentifier:tid];
        if (task) [task cancel];
        CFRelease(handle);
    }
}
void hn_stream_error_free(char *error) { free(error); }
