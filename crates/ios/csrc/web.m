// The app's own web view: a full-screen page with a title and a Done button, for signing in to a
// source and for passing a site's browser check by hand. The person does everything in it; the
// app only reads the cookies and the view's identity back when Done is pressed. Main thread only.
#import <UIKit/UIKit.h>
#import <WebKit/WebKit.h>
#include <stdint.h>

typedef void (*hw_done_cb)(const char *json);

@interface HoloWeb : UIViewController <WKNavigationDelegate>
@property(strong) WKWebView *web;
@property(strong) UILabel *titleLabel;
@property(copy) NSString *startUrl;
@property(copy) NSString *shownTitle;
@property(assign) hw_done_cb done;
@end

static HoloWeb *current = nil;

@implementation HoloWeb
- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = [UIColor colorWithWhite:0.05 alpha:1];
    UIView *bar = [UIView new];
    bar.backgroundColor = [UIColor colorWithWhite:0.08 alpha:1];
    bar.translatesAutoresizingMaskIntoConstraints = NO;
    UILabel *t = [UILabel new];
    t.text = self.shownTitle.length ? self.shownTitle : @"Web page";
    t.textColor = [UIColor colorWithWhite:0.96 alpha:1];
    t.font = [UIFont boldSystemFontOfSize:16];
    t.lineBreakMode = NSLineBreakByTruncatingTail;
    t.translatesAutoresizingMaskIntoConstraints = NO;
    t.accessibilityIdentifier = @"web-title";
    self.titleLabel = t;
    UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
    [b setTitle:@"Done" forState:UIControlStateNormal];
    b.titleLabel.font = [UIFont boldSystemFontOfSize:16];
    b.translatesAutoresizingMaskIntoConstraints = NO;
    b.accessibilityIdentifier = @"web-done";
    [b addTarget:self action:@selector(finish) forControlEvents:UIControlEventTouchUpInside];
    WKWebViewConfiguration *cfg = [WKWebViewConfiguration new];
    // The default store: a sign-in stays after the app is closed, as in a browser.
    cfg.websiteDataStore = [WKWebsiteDataStore defaultDataStore];
    self.web = [[WKWebView alloc] initWithFrame:CGRectZero configuration:cfg];
    self.web.navigationDelegate = self;
    self.web.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:self.web];
    [self.view addSubview:bar];
    [bar addSubview:t];
    [bar addSubview:b];
    UILayoutGuide *g = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [bar.topAnchor constraintEqualToAnchor:self.view.topAnchor],
        [bar.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [bar.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [bar.bottomAnchor constraintEqualToAnchor:g.topAnchor constant:48],
        [t.leadingAnchor constraintEqualToAnchor:bar.leadingAnchor constant:16],
        [t.centerYAnchor constraintEqualToAnchor:g.topAnchor constant:24],
        [t.trailingAnchor constraintLessThanOrEqualToAnchor:b.leadingAnchor constant:-12],
        [b.trailingAnchor constraintEqualToAnchor:bar.trailingAnchor constant:-16],
        [b.centerYAnchor constraintEqualToAnchor:g.topAnchor constant:24],
        [self.web.topAnchor constraintEqualToAnchor:bar.bottomAnchor],
        [self.web.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [self.web.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [self.web.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
    ]];
    NSURL *u = [self.startUrl hasPrefix:@"/"] ? [NSURL fileURLWithPath:self.startUrl] : [NSURL URLWithString:self.startUrl];
    if (!u) return;
    if (u.isFileURL) {
        [self.web loadFileURL:u allowingReadAccessToURL:[u URLByDeletingLastPathComponent]];
    } else {
        [self.web loadRequest:[NSURLRequest requestWithURL:u]];
    }
}

- (void)webView:(WKWebView *)w didFinishNavigation:(WKNavigation *)n {
    if (w.title.length) self.titleLabel.text = w.title;
}

- (void)finish {
    WKWebView *w = self.web;
    NSString *start = self.startUrl;
    hw_done_cb cb = self.done;
    [w evaluateJavaScript:@"navigator.userAgent" completionHandler:^(id ua, NSError *e) {
        [w.configuration.websiteDataStore.httpCookieStore getAllCookies:^(NSArray<NSHTTPCookie *> *all) {
            NSMutableArray *list = [NSMutableArray array];
            for (NSHTTPCookie *c in all) {
                [list addObject:@{@"domain" : c.domain ?: @"", @"path" : c.path ?: @"/", @"name" : c.name ?: @"", @"value" : c.value ?: @"",
                                  @"secure" : @(c.isSecure), @"expires_ms" : @(c.expiresDate ? (int64_t)([c.expiresDate timeIntervalSince1970] * 1000) : 0)}];
            }
            NSDictionary *out = @{@"url" : start ?: @"", @"ua" : [ua isKindOfClass:[NSString class]] ? ua : @"", @"cookies" : list};
            NSData *d = [NSJSONSerialization dataWithJSONObject:out options:0 error:nil];
            NSString *s = d ? [[NSString alloc] initWithData:d encoding:NSUTF8StringEncoding] : @"";
            [self dismissViewControllerAnimated:YES completion:nil];
            current = nil;
            if (cb) cb(s.UTF8String);
        }];
    }];
}
@end

static UIViewController *top_controller(void) {
    UIWindow *win = nil;
    for (UIScene *sc in UIApplication.sharedApplication.connectedScenes) {
        if (![sc isKindOfClass:[UIWindowScene class]]) continue;
        for (UIWindow *w in ((UIWindowScene *)sc).windows) {
            if (w.isKeyWindow) win = w;
        }
        if (!win) win = ((UIWindowScene *)sc).windows.firstObject;
    }
    UIViewController *vc = win.rootViewController;
    while (vc.presentedViewController) vc = vc.presentedViewController;
    return vc;
}

// Shows `url` (an address, or the path of a page in the app's own folder). `done` is called with the
// cookies and identity as JSON when the person presses Done. Returns 0 when it cannot be shown.
int hw_open(const char *url, const char *title, hw_done_cb done) {
    if (current) return 0;
    UIViewController *top = top_controller();
    if (!top) return 0;
    HoloWeb *w = [HoloWeb new];
    w.startUrl = [NSString stringWithUTF8String:url];
    w.shownTitle = [NSString stringWithUTF8String:title];
    w.done = done;
    w.modalPresentationStyle = UIModalPresentationFullScreen;
    current = w;
    [top presentViewController:w animated:YES completion:nil];
    return 1;
}

// A web view is on screen.
int hw_is_open(void) {
    return current != nil;
}
