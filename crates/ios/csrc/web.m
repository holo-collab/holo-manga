// The app's own web view: a full-screen page with a title and a Done button, for signing in to a
// source and for passing a site's browser check by hand. The person does everything in it; the
// app only reads the cookies and the view's identity back when Done is pressed. Main thread only.
#import <UIKit/UIKit.h>
#import <WebKit/WebKit.h>
#import <Network/Network.h>
#include <stdint.h>

typedef void (*hw_done_cb)(const char *json);
typedef void (*hw_log_cb)(const char *line);

static hw_log_cb log_cb = NULL;
static void wlog(NSString *line) {
    if (log_cb) log_cb(line.UTF8String);
}

// The people-facing words for a page that could not load (the raw code goes to the log).
static NSString *plain_reason(NSError *e, NSDictionary *messages) {
    if (![e.domain isEqualToString:NSURLErrorDomain]) return messages[@"The page could not be opened."] ?: @"The page could not be opened.";
    switch (e.code) {
        case NSURLErrorCannotFindHost: case NSURLErrorDNSLookupFailed: return messages[@"The address of this site could not be found."] ?: @"The address of this site could not be found.";
        case NSURLErrorCannotConnectToHost: return messages[@"The site refused the connection."] ?: @"The site refused the connection.";
        case NSURLErrorTimedOut: return messages[@"The site did not answer in time."] ?: @"The site did not answer in time.";
        case NSURLErrorNotConnectedToInternet: case NSURLErrorNetworkConnectionLost: return messages[@"There is no connection to the internet."] ?: @"There is no connection to the internet.";
        case NSURLErrorSecureConnectionFailed: case NSURLErrorServerCertificateUntrusted: case NSURLErrorServerCertificateHasBadDate:
        case NSURLErrorServerCertificateHasUnknownRoot: case NSURLErrorServerCertificateNotYetValid: return messages[@"A secure connection to the site could not be made."] ?: @"A secure connection to the site could not be made.";
        default: return messages[@"The page could not be opened."] ?: @"The page could not be opened.";
    }
}

@interface HoloWeb : UIViewController <WKNavigationDelegate, WKUIDelegate>
@property(strong) WKWebView *web;
@property(strong) UILabel *titleLabel;
@property(strong) UIProgressView *progressBar;
@property(copy) NSString *startUrl;
@property(copy) NSString *shownTitle;
@property(copy) NSDictionary *messages;
@property(assign) hw_done_cb done;
@property(assign) int proxyPort;
@property(strong) UIView *failView;
@property(strong) UILabel *failLabel;
@property(assign) BOOL observingProgress;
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
    t.text = self.shownTitle.length ? self.shownTitle : (self.messages[@"Web page"] ?: @"Web page");
    t.textColor = [UIColor colorWithWhite:0.96 alpha:1];
    t.font = [UIFont boldSystemFontOfSize:16];
    t.lineBreakMode = NSLineBreakByTruncatingTail;
    t.translatesAutoresizingMaskIntoConstraints = NO;
    t.accessibilityIdentifier = @"web-title";
    self.titleLabel = t;
    UIButton *safariBtn = [UIButton buttonWithType:UIButtonTypeSystem];
    UIImage *safariImg = [UIImage systemImageNamed:@"safari"];
    if (safariImg) {
        [safariBtn setImage:safariImg forState:UIControlStateNormal];
    } else {
        [safariBtn setTitle:@"Safari" forState:UIControlStateNormal];
    }
    safariBtn.translatesAutoresizingMaskIntoConstraints = NO;
    safariBtn.accessibilityIdentifier = @"web-safari";
    [safariBtn addTarget:self action:@selector(openExternal) forControlEvents:UIControlEventTouchUpInside];
    [safariBtn setContentCompressionResistancePriority:UILayoutPriorityRequired forAxis:UILayoutConstraintAxisHorizontal];
    [safariBtn setContentHuggingPriority:UILayoutPriorityRequired forAxis:UILayoutConstraintAxisHorizontal];
    UIButton *b = [UIButton buttonWithType:UIButtonTypeSystem];
    [b setTitle:(self.messages[@"Done"] ?: @"Done") forState:UIControlStateNormal];
    b.titleLabel.font = [UIFont boldSystemFontOfSize:16];
    b.translatesAutoresizingMaskIntoConstraints = NO;
    b.accessibilityIdentifier = @"web-done";
    [b addTarget:self action:@selector(finish) forControlEvents:UIControlEventTouchUpInside];
    // A long page title gives way; the Safari and Done buttons always keep their full width.
    [b setContentCompressionResistancePriority:UILayoutPriorityRequired forAxis:UILayoutConstraintAxisHorizontal];
    [b setContentHuggingPriority:UILayoutPriorityRequired forAxis:UILayoutConstraintAxisHorizontal];
    [t setContentCompressionResistancePriority:UILayoutPriorityDefaultLow forAxis:UILayoutConstraintAxisHorizontal];
    [t setContentHuggingPriority:UILayoutPriorityDefaultLow forAxis:UILayoutConstraintAxisHorizontal];
    WKWebViewConfiguration *cfg = [WKWebViewConfiguration new];
    // The default store: a sign-in stays after the app is closed, as in a browser.
    cfg.websiteDataStore = [WKWebsiteDataStore defaultDataStore];
    // When the app's secure address lookup is on, the view's connections go through the app's own loopback
    // proxy (it only resolves the name and passes the bytes through; the page's encryption is untouched).
    if (@available(iOS 17.0, *)) {
        if (self.proxyPort > 0) {
            nw_endpoint_t ep = nw_endpoint_create_host("127.0.0.1", [[NSString stringWithFormat:@"%d", self.proxyPort] UTF8String]);
            nw_proxy_config_t pc = nw_proxy_config_create_http_connect(ep, NULL);
            cfg.websiteDataStore.proxyConfigurations = @[ pc ];
            wlog([NSString stringWithFormat:@"web view: using the app's address lookup through its loopback proxy (port %d)", self.proxyPort]);
        } else {
            cfg.websiteDataStore.proxyConfigurations = @[];
            wlog(@"web view: using the system's address lookup");
        }
    }
    self.web = [[WKWebView alloc] initWithFrame:CGRectZero configuration:cfg];
    self.web.navigationDelegate = self;
    self.web.UIDelegate = self;
    self.web.allowsBackForwardNavigationGestures = YES;
    self.web.translatesAutoresizingMaskIntoConstraints = NO;
    [self.web addObserver:self forKeyPath:@"estimatedProgress" options:NSKeyValueObservingOptionNew context:NULL];
    self.observingProgress = YES;
    UIProgressView *prog = [[UIProgressView alloc] initWithProgressViewStyle:UIProgressViewStyleBar];
    prog.translatesAutoresizingMaskIntoConstraints = NO;
    prog.progressTintColor = [UIColor systemBlueColor];
    prog.trackTintColor = [UIColor clearColor];
    prog.progress = 0.08f;
    self.progressBar = prog;
    [self.view addSubview:self.web];
    [self.view addSubview:bar];
    [self.view addSubview:prog];
    [bar addSubview:t];
    [bar addSubview:safariBtn];
    [bar addSubview:b];
    UILayoutGuide *g = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [bar.topAnchor constraintEqualToAnchor:self.view.topAnchor],
        [bar.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [bar.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [bar.bottomAnchor constraintEqualToAnchor:g.topAnchor constant:48],
        [t.leadingAnchor constraintEqualToAnchor:bar.leadingAnchor constant:16],
        [t.centerYAnchor constraintEqualToAnchor:g.topAnchor constant:24],
        [t.trailingAnchor constraintLessThanOrEqualToAnchor:safariBtn.leadingAnchor constant:-12],
        [safariBtn.trailingAnchor constraintEqualToAnchor:b.leadingAnchor constant:-14],
        [safariBtn.centerYAnchor constraintEqualToAnchor:g.topAnchor constant:24],
        [b.trailingAnchor constraintEqualToAnchor:bar.trailingAnchor constant:-16],
        [b.centerYAnchor constraintEqualToAnchor:g.topAnchor constant:24],
        [prog.topAnchor constraintEqualToAnchor:bar.bottomAnchor],
        [prog.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [prog.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [prog.heightAnchor constraintEqualToConstant:2.5],
        [self.web.topAnchor constraintEqualToAnchor:bar.bottomAnchor],
        [self.web.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [self.web.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [self.web.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
    ]];
    UIView *fv = [UIView new];
    fv.backgroundColor = [UIColor colorWithWhite:0.97 alpha:1];
    fv.translatesAutoresizingMaskIntoConstraints = NO;
    fv.hidden = YES;
    UILabel *fl = [UILabel new];
    fl.numberOfLines = 0;
    fl.textAlignment = NSTextAlignmentCenter;
    fl.textColor = [UIColor colorWithWhite:0.15 alpha:1];
    fl.font = [UIFont systemFontOfSize:17];
    fl.translatesAutoresizingMaskIntoConstraints = NO;
    fl.accessibilityIdentifier = @"web-failed";
    UIButton *fb = [UIButton buttonWithType:UIButtonTypeSystem];
    [fb setTitle:(self.messages[@"Try again"] ?: @"Try again") forState:UIControlStateNormal];
    fb.titleLabel.font = [UIFont boldSystemFontOfSize:17];
    fb.translatesAutoresizingMaskIntoConstraints = NO;
    fb.accessibilityIdentifier = @"web-retry";
    [fb addTarget:self action:@selector(retry) forControlEvents:UIControlEventTouchUpInside];
    [self.view addSubview:fv];
    [fv addSubview:fl];
    [fv addSubview:fb];
    [NSLayoutConstraint activateConstraints:@[
        [fv.topAnchor constraintEqualToAnchor:bar.bottomAnchor],
        [fv.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [fv.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [fv.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
        [fl.centerYAnchor constraintEqualToAnchor:fv.centerYAnchor constant:-40],
        [fl.leadingAnchor constraintEqualToAnchor:fv.leadingAnchor constant:32],
        [fl.trailingAnchor constraintEqualToAnchor:fv.trailingAnchor constant:-32],
        [fb.topAnchor constraintEqualToAnchor:fl.bottomAnchor constant:20],
        [fb.centerXAnchor constraintEqualToAnchor:fv.centerXAnchor],
    ]];
    self.failView = fv;
    self.failLabel = fl;
    [self load];
}

- (void)dealloc {
    if (self.observingProgress && self.web) {
        [self.web removeObserver:self forKeyPath:@"estimatedProgress"];
        self.observingProgress = NO;
    }
}

- (void)viewDidDisappear:(BOOL)animated {
    [super viewDidDisappear:animated];
    if ((self.isBeingDismissed || self.presentingViewController == nil) && current == self) {
        current = nil;
    }
}

- (void)observeValueForKeyPath:(NSString *)keyPath ofObject:(id)object change:(NSDictionary *)change context:(void *)context {
    if ([keyPath isEqualToString:@"estimatedProgress"] && object == self.web) {
        float p = (float)self.web.estimatedProgress;
        self.progressBar.hidden = (p >= 1.0f);
        [self.progressBar setProgress:p < 0.08f ? 0.08f : p animated:YES];
    }
}

- (void)openExternal {
    NSURL *u = self.web.URL ?: [NSURL URLWithString:self.startUrl];
    if (u && ([u.scheme isEqualToString:@"https"] || [u.scheme isEqualToString:@"http"])) {
        [UIApplication.sharedApplication openURL:u options:@{} completionHandler:nil];
    }
}

- (WKWebView *)webView:(WKWebView *)w createWebViewWithConfiguration:(WKWebViewConfiguration *)cfg forNavigationAction:(WKNavigationAction *)action windowFeatures:(WKWindowFeatures *)features {
    if (!action.targetFrame.isMainFrame && action.request.URL) {
        [w loadRequest:action.request];
    }
    return nil;
}

- (void)load {
    NSURL *u = nil;
    if ([self.startUrl hasPrefix:@"/"]) {
        u = [NSURL fileURLWithPath:self.startUrl];
    } else {
        u = [NSURL URLWithString:self.startUrl];
        if (!u && self.startUrl.length) {
            NSString *enc = [self.startUrl stringByAddingPercentEncodingWithAllowedCharacters:[NSCharacterSet URLFragmentAllowedCharacterSet]];
            if (enc) u = [NSURL URLWithString:enc];
        }
    }
    if (!u) {
        wlog([NSString stringWithFormat:@"web view: invalid url \"%@\"", self.startUrl ?: @""]);
        self.failLabel.text = self.messages[@"This page could not be loaded."] ?: @"This page could not be loaded.";
        self.failView.hidden = NO;
        self.progressBar.hidden = YES;
        return;
    }
    self.progressBar.hidden = NO;
    [self.progressBar setProgress:0.08f animated:NO];
    if (u.isFileURL) {
        [self.web loadFileURL:u allowingReadAccessToURL:[u URLByDeletingLastPathComponent]];
    } else {
        [self.web loadRequest:[NSURLRequest requestWithURL:u]];
    }
}

- (void)retry {
    self.failView.hidden = YES;
    [self load];
}

- (void)failed:(NSError *)e {
    if ([e.domain isEqualToString:NSURLErrorDomain] && e.code == NSURLErrorCancelled) return;
    wlog([NSString stringWithFormat:@"web view: load failed, %@ %ld: %@", e.domain, (long)e.code, e.localizedDescription]);
    self.failLabel.text = [NSString stringWithFormat:@"%@\n%@", self.messages[@"This page could not be loaded."] ?: @"This page could not be loaded.", plain_reason(e, self.messages)];
    self.failView.hidden = NO;
}

- (void)webView:(WKWebView *)w didFailProvisionalNavigation:(WKNavigation *)n withError:(NSError *)e { [self failed:e]; }
- (void)webView:(WKWebView *)w didFailNavigation:(WKNavigation *)n withError:(NSError *)e { [self failed:e]; }

- (void)webView:(WKWebView *)w didCommitNavigation:(WKNavigation *)n {
    wlog([NSString stringWithFormat:@"web view: page started loading, %@", w.URL.host ?: @""]);
}

- (void)webView:(WKWebView *)w didFinishNavigation:(WKNavigation *)n {
    if (w.title.length) self.titleLabel.text = w.title;
    wlog([NSString stringWithFormat:@"web view: loaded, host %@, title \"%@\"", w.URL.host ?: @"", w.title ?: @""]);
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
void hw_set_log(hw_log_cb cb) { log_cb = cb; }

int hw_open(const char *url, const char *title, const char *messages, int proxy_port, hw_done_cb done) {
    if (current) return 0;
    UIViewController *top = top_controller();
    if (!top) return 0;
    HoloWeb *w = [HoloWeb new];
    w.startUrl = [NSString stringWithUTF8String:url];
    w.shownTitle = [NSString stringWithUTF8String:title];
    NSData *data = [[NSString stringWithUTF8String:messages] dataUsingEncoding:NSUTF8StringEncoding];
    w.messages = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    w.done = done;
    w.proxyPort = proxy_port;
    w.modalPresentationStyle = UIModalPresentationFullScreen;
    current = w;
    [top presentViewController:w animated:YES completion:nil];
    return 1;
}

// A web view is on screen.
int hw_is_open(void) {
    return current != nil;
}
