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

static NSURLSession *shared_send_session(int proxy_port, HoloNet **delegate_out) {
    static NSLock *lock = nil;
    static NSMutableDictionary<NSNumber *, NSURLSession *> *sessions = nil;
    static NSMutableDictionary<NSNumber *, HoloNet *> *delegates = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        lock = [NSLock new];
        sessions = [NSMutableDictionary new];
        delegates = [NSMutableDictionary new];
    });
    NSNumber *key = @(proxy_port > 0 ? proxy_port : 0);
    [lock lock];
    NSURLSession *s = sessions[key];
    HoloNet *d = delegates[key];
    if (!s || !d) {
        if (sessions.count >= 4) {
            for (NSNumber *oldKey in sessions.allKeys) {
                if (![oldKey isEqual:@0]) {
                    [sessions[oldKey] finishTasksAndInvalidate];
                    [sessions removeObjectForKey:oldKey];
                    [delegates removeObjectForKey:oldKey];
                    break;
                }
            }
        }
        NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        cfg.HTTPShouldSetCookies = NO;
        cfg.HTTPCookieAcceptPolicy = NSHTTPCookieAcceptPolicyNever;
        cfg.HTTPMaximumConnectionsPerHost = 12;
        cfg.timeoutIntervalForRequest = 60;
        cfg.timeoutIntervalForResource = 180;
        cfg.URLCache = nil;
        if (proxy_port > 0) {
            // The lookup proxy on the loopback (it handles CONNECT, so only secure addresses use it; a plain http address is looked up by the system).
            cfg.connectionProxyDictionary = @{@"HTTPSEnable" : @1, @"HTTPSProxy" : @"127.0.0.1", @"HTTPSPort" : @(proxy_port)};
        }
        d = [HoloNet new];
        NSOperationQueue *q = [NSOperationQueue new];
        s = [NSURLSession sessionWithConfiguration:cfg delegate:d delegateQueue:q];
        sessions[key] = s;
        delegates[key] = d;
    }
    [lock unlock];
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
        if (dispatch_semaphore_wait(h.done, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(timeout_s + 5) * NSEC_PER_SEC)) != 0) {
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

// A pull stream: the delegate hands over one bounded piece and waits until Rust consumes it.
// Closing wakes both sides; the session retains the delegate until completion, so no callback
// can refer to Rust-owned memory after the caller drops the stream.
@interface HoloStream : NSObject <NSURLSessionDataDelegate>
@property(strong) NSCondition *condition;
@property(strong) NSData *piece;
@property(assign) NSUInteger offset;
@property(assign) uint64_t received;
@property(assign) uint64_t limit;
@property(assign) BOOL closed;
@property(assign) BOOL complete;
@property(strong) NSString *failure;
@property(strong) NSHTTPURLResponse *response;
@property(strong) NSURLSession *session;
@property(strong) NSURLSessionDataTask *task;
@property(assign) int timeout;
@end

@implementation HoloStream
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t willPerformHTTPRedirection:(NSHTTPURLResponse *)r newRequest:(NSURLRequest *)n completionHandler:(void (^)(NSURLRequest *))h {
    h(nil);
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveResponse:(NSURLResponse *)r completionHandler:(void (^)(NSURLSessionResponseDisposition))h {
    [self.condition lock];
    self.response = [r isKindOfClass:[NSHTTPURLResponse class]] ? (NSHTTPURLResponse *)r : nil;
    if (!self.response) self.failure = @"no answer";
    [self.condition broadcast];
    BOOL stop = self.closed || !self.response;
    [self.condition unlock];
    h(stop ? NSURLSessionResponseCancel : NSURLSessionResponseAllow);
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveData:(NSData *)d {
    [t suspend];
    [self.condition lock];
    if ((uint64_t)d.length > self.limit - self.received) {
        self.failure = @"the answer is too large";
        [self.condition broadcast];
        [self.condition unlock];
        [t cancel];
        return;
    }
    self.received += d.length;
    NSUInteger at = 0;
    while (at < d.length && !self.closed) {
        NSUInteger count = MIN((NSUInteger)(64 * 1024), d.length - at);
        self.piece = [d subdataWithRange:NSMakeRange(at, count)];
        self.offset = 0;
        [self.condition broadcast];
        while (self.piece && !self.closed) {
            if (![self.condition waitUntilDate:[NSDate dateWithTimeIntervalSinceNow:self.timeout]]) {
                self.failure = @"timed out";
                self.closed = YES;
            }
        }
        at += count;
    }
    BOOL stop = self.closed;
    [self.condition unlock];
    if (stop) [t cancel];
    else [t resume];
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t didCompleteWithError:(NSError *)e {
    [self.condition lock];
    if (e && !self.failure && !self.closed) self.failure = [NSString stringWithFormat:@"%@ %ld: %@", e.domain, (long)e.code, e.localizedDescription];
    self.complete = YES;
    [self.condition broadcast];
    [self.condition unlock];
    [s finishTasksAndInvalidate];
    self.task = nil;
    self.session = nil;
}
@end

void *hn_stream_open(const char *url, const char *hdrs, int timeout_s, uint64_t limit, int proxy_port, hn_result *out) {
    memset(out, 0, sizeof(*out));
    @autoreleasepool {
        NSURL *u = [NSURL URLWithString:[NSString stringWithUTF8String:url]];
        if (!u) { out->error = dupstr(@"bad address"); return NULL; }
        NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:u];
        req.HTTPShouldHandleCookies = NO;
        NSArray<NSString *> *parts = [[NSString stringWithUTF8String:hdrs] componentsSeparatedByString:@"\n"];
        for (NSUInteger i = 0; i + 1 < parts.count; i += 2) {
            if (parts[i].length) [req setValue:parts[i + 1] forHTTPHeaderField:parts[i]];
        }
        NSURLSessionConfiguration *cfg = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        cfg.HTTPShouldSetCookies = NO;
        cfg.HTTPCookieAcceptPolicy = NSHTTPCookieAcceptPolicyNever;
        cfg.timeoutIntervalForRequest = timeout_s;
        cfg.timeoutIntervalForResource = DBL_MAX;
        cfg.URLCache = nil;
        if (proxy_port > 0) cfg.connectionProxyDictionary = @{@"HTTPSEnable" : @1, @"HTTPSProxy" : @"127.0.0.1", @"HTTPSPort" : @(proxy_port)};
        HoloStream *h = [HoloStream new];
        h.condition = [NSCondition new];
        h.limit = limit;
        h.timeout = timeout_s;
        NSOperationQueue *q = [NSOperationQueue new];
        q.maxConcurrentOperationCount = 1;
        h.session = [NSURLSession sessionWithConfiguration:cfg delegate:h delegateQueue:q];
        h.task = [h.session dataTaskWithRequest:req];
        [h.condition lock];
        [h.task resume];
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:timeout_s];
        while (!h.response && !h.failure && !h.complete) {
            if (![h.condition waitUntilDate:deadline]) { h.failure = @"timed out"; break; }
        }
        if (h.failure || !h.response) {
            out->error = dupstr(h.failure ?: @"no answer");
            h.closed = YES;
            [h.condition broadcast];
            [h.condition unlock];
            [h.session invalidateAndCancel];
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
        [h.condition lock];
        NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:h.timeout];
        while (!h.piece && !h.failure && !h.complete && !h.closed) {
            if (![h.condition waitUntilDate:deadline]) { h.failure = @"timed out"; break; }
        }
        intptr_t n = 0;
        if (h.failure) {
            *error = dupstr(h.failure);
            n = -1;
        } else if (h.piece) {
            n = (intptr_t)MIN(cap, h.piece.length - h.offset);
            memcpy(dst, (const uint8_t *)h.piece.bytes + h.offset, (size_t)n);
            h.offset += (NSUInteger)n;
            if (h.offset == h.piece.length) h.piece = nil;
            [h.condition broadcast];
        }
        [h.condition unlock];
        return n;
    }
}

void hn_stream_close(void *handle) {
    @autoreleasepool {
        HoloStream *h = (__bridge HoloStream *)handle;
        [h.condition lock];
        h.closed = YES;
        h.piece = nil;
        [h.condition broadcast];
        [h.condition unlock];
        [h.session invalidateAndCancel];
        CFRelease(handle);
    }
}
void hn_stream_error_free(char *error) { free(error); }
