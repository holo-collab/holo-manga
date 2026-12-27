// macOS native network stack (NSURLSession) for desktop WASM extensions.
// Mirrors crates/ios/csrc/nativenet.m so cookies earned in WKWebView (holo-browser)
// carry over cleanly on the exact same Apple CFNetwork TLS + HTTP/2 stack.
#import <Foundation/Foundation.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    int status;
    char *headers; // "name\nvalue\n" pairs
    uint8_t *body;
    size_t body_len;
    void *handle;
    char *error;
} hdn_result;

@interface HoloDesktopNetTask : NSObject
@property(strong) NSMutableData *data;
@property(assign) size_t maxBody;
@property(assign) BOOL tooBig;
@property(strong) NSHTTPURLResponse *response;
@property(strong) NSError *error;
@property(strong) dispatch_semaphore_t done;
@end

@implementation HoloDesktopNetTask
@end

@interface HoloDesktopNet : NSObject <NSURLSessionDataDelegate>
@property(strong) NSMutableDictionary<NSNumber *, HoloDesktopNetTask *> *tasks;
@end

@implementation HoloDesktopNet
- (instancetype)init {
    self = [super init];
    if (self) _tasks = [NSMutableDictionary new];
    return self;
}
- (void)registerTask:(HoloDesktopNetTask *)state forIdentifier:(NSUInteger)tid {
    @synchronized(self.tasks) { self.tasks[@(tid)] = state; }
}
- (HoloDesktopNetTask *)taskFor:(NSURLSessionTask *)t {
    @synchronized(self.tasks) { return self.tasks[@(t.taskIdentifier)]; }
}
- (HoloDesktopNetTask *)takeTaskFor:(NSURLSessionTask *)t {
    NSNumber *k = @(t.taskIdentifier);
    @synchronized(self.tasks) {
        HoloDesktopNetTask *s = self.tasks[k];
        if (s) [self.tasks removeObjectForKey:k];
        return s;
    }
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t willPerformHTTPRedirection:(NSHTTPURLResponse *)r newRequest:(NSURLRequest *)n completionHandler:(void (^)(NSURLRequest *))h {
    h(nil); // return 3xx directly; caller or module handles redirects
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveResponse:(NSURLResponse *)r completionHandler:(void (^)(NSURLSessionResponseDisposition))h {
    HoloDesktopNetTask *st = [self taskFor:t];
    if (!st) { h(NSURLSessionResponseCancel); return; }
    st.response = [r isKindOfClass:[NSHTTPURLResponse class]] ? (NSHTTPURLResponse *)r : nil;
    h(NSURLSessionResponseAllow);
}
- (void)URLSession:(NSURLSession *)s dataTask:(NSURLSessionDataTask *)t didReceiveData:(NSData *)d {
    HoloDesktopNetTask *st = [self taskFor:t];
    if (!st) { [t cancel]; return; }
    if (st.data.length + d.length > st.maxBody) {
        st.tooBig = YES;
        [t cancel];
        return;
    }
    [st.data appendData:d];
}
- (void)URLSession:(NSURLSession *)s task:(NSURLSessionTask *)t didCompleteWithError:(NSError *)e {
    HoloDesktopNetTask *st = [self takeTaskFor:t];
    if (!st) return;
    st.error = e;
    dispatch_semaphore_signal(st.done);
}
@end

static NSURLSession *shared_desktop_session(int proxy_port, HoloDesktopNet **delegate_out) {
    static NSLock *lock = nil;
    static NSMutableDictionary<NSNumber *, NSURLSession *> *sessions = nil;
    static NSMutableDictionary<NSNumber *, HoloDesktopNet *> *delegates = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        lock = [NSLock new];
        sessions = [NSMutableDictionary new];
        delegates = [NSMutableDictionary new];
    });
    NSNumber *key = @(proxy_port > 0 ? proxy_port : 0);
    [lock lock];
    NSURLSession *s = sessions[key];
    HoloDesktopNet *d = delegates[key];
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
            cfg.connectionProxyDictionary = @{@"HTTPSEnable" : @1, @"HTTPSProxy" : @"127.0.0.1", @"HTTPSPort" : @(proxy_port)};
        }
        d = [HoloDesktopNet new];
        NSOperationQueue *q = [NSOperationQueue new];
        q.qualityOfService = NSQualityOfServiceUtility;
        q.maxConcurrentOperationCount = 2;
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
    if (c) strcpy(c, u);
    return c;
}

int hdn_available(void) {
    return 1;
}

void hdn_send(const char *method, const char *url, const char *hdrs, const uint8_t *body, size_t blen, int timeout_s, size_t max_body, int proxy_port, hdn_result *out) {
    memset(out, 0, sizeof(*out));
    @autoreleasepool {
        NSURL *u = [NSURL URLWithString:[NSString stringWithUTF8String:url]];
        if (!u) {
            out->error = dupstr(@"bad address");
            return;
        }
        NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:u];
        req.HTTPMethod = [NSString stringWithUTF8String:method];
        req.HTTPShouldHandleCookies = NO;
        req.timeoutInterval = timeout_s;
        NSArray<NSString *> *parts = [[NSString stringWithUTF8String:hdrs] componentsSeparatedByString:@"\n"];
        for (NSUInteger i = 0; i + 1 < parts.count; i += 2) {
            if (parts[i].length) [req setValue:parts[i + 1] forHTTPHeaderField:parts[i]];
        }
        if (blen > 0) req.HTTPBody = [NSData dataWithBytes:body length:blen];
        HoloDesktopNet *delegate = nil;
        NSURLSession *s = shared_desktop_session(proxy_port, &delegate);
        HoloDesktopNetTask *h = [HoloDesktopNetTask new];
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

void hdn_free(hdn_result *r) {
    free(r->headers);
    if (r->handle) CFRelease(r->handle);
    free(r->error);
}
