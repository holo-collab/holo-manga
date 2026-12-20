// Built-in iOS QR scanner using AVFoundation (camera preview + hardware QR detection). Main thread UI.
#import <UIKit/UIKit.h>
#import <AVFoundation/AVFoundation.h>

typedef void (*hqr_done_cb)(const char *code, int manual_requested);
// Called per scanned QR code: 0 = single QR (finish), 1 = multi-QR frame (keep scanning), 2 = multi-QR complete.
typedef int (*hqr_frame_cb)(const char *code, char *status_buf, int status_cap, float *progress_out);

@interface HoloQrScanner : UIViewController <AVCaptureMetadataOutputObjectsDelegate>
@property(copy) NSString *titleText;
@property(copy) NSString *cancelText;
@property(copy) NSString *manualText;
@property(copy) NSString *noCamText;
@property(copy) NSString *deniedText;
@property(assign) hqr_done_cb done;
@property(assign) hqr_frame_cb onFrame;
@property(strong) AVCaptureSession *session;
@property(strong) AVCaptureVideoPreviewLayer *preview;
@property(strong) UILabel *statusLabel;
@property(strong) UIProgressView *progressView;
@property(assign) BOOL finished;
@end

static HoloQrScanner *qr_current = nil;

@implementation HoloQrScanner

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = [UIColor blackColor];

    // Header overlay
    UIView *topBar = [UIView new];
    topBar.backgroundColor = [UIColor colorWithWhite:0 alpha:0.68];
    topBar.translatesAutoresizingMaskIntoConstraints = NO;
    UILabel *titleLbl = [UILabel new];
    titleLbl.text = self.titleText ?: @"Export with QR";
    titleLbl.textColor = [UIColor whiteColor];
    titleLbl.font = [UIFont boldSystemFontOfSize:18];
    titleLbl.textAlignment = NSTextAlignmentCenter;
    titleLbl.translatesAutoresizingMaskIntoConstraints = NO;
    UILabel *subLbl = [UILabel new];
    subLbl.text = @"";
    subLbl.textColor = [UIColor colorWithWhite:0.75 alpha:1];
    subLbl.font = [UIFont systemFontOfSize:14];
    subLbl.textAlignment = NSTextAlignmentCenter;
    subLbl.numberOfLines = 0;
    subLbl.translatesAutoresizingMaskIntoConstraints = NO;
    self.statusLabel = subLbl;
    UIProgressView *prog = [[UIProgressView alloc] initWithProgressViewStyle:UIProgressViewStyleDefault];
    prog.progressTintColor = [UIColor colorWithRed:0x33/255.0 green:0xB5/255.0 blue:0xE5/255.0 alpha:1];
    prog.trackTintColor = [UIColor colorWithWhite:1 alpha:0.25];
    prog.progress = 0.0;
    prog.hidden = YES;
    prog.translatesAutoresizingMaskIntoConstraints = NO;
    self.progressView = prog;
    [topBar addSubview:titleLbl];
    [topBar addSubview:subLbl];
    [topBar addSubview:prog];
    [self.view addSubview:topBar];

    // Cyan reticle
    UIView *reticle = [UIView new];
    reticle.layer.borderColor = [UIColor colorWithRed:0x33/255.0 green:0xB5/255.0 blue:0xE5/255.0 alpha:1].CGColor;
    reticle.layer.borderWidth = 3.0;
    reticle.layer.cornerRadius = 10.0;
    reticle.userInteractionEnabled = NO;
    reticle.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:reticle];

    // Bottom action bar
    UIView *botBar = [UIView new];
    botBar.backgroundColor = [UIColor colorWithWhite:0 alpha:0.75];
    botBar.translatesAutoresizingMaskIntoConstraints = NO;
    UIButton *manualBtn = [UIButton buttonWithType:UIButtonTypeSystem];
    [manualBtn setTitle:(self.manualText ?: @"Enter code manually") forState:UIControlStateNormal];
    [manualBtn setTitleColor:[UIColor colorWithRed:0x33/255.0 green:0xB5/255.0 blue:0xE5/255.0 alpha:1] forState:UIControlStateNormal];
    manualBtn.titleLabel.font = [UIFont boldSystemFontOfSize:16];
    manualBtn.translatesAutoresizingMaskIntoConstraints = NO;
    [manualBtn addTarget:self action:@selector(onManual) forControlEvents:UIControlEventTouchUpInside];

    UIButton *cancelBtn = [UIButton buttonWithType:UIButtonTypeSystem];
    [cancelBtn setTitle:(self.cancelText ?: @"Cancel") forState:UIControlStateNormal];
    [cancelBtn setTitleColor:[UIColor whiteColor] forState:UIControlStateNormal];
    cancelBtn.titleLabel.font = [UIFont systemFontOfSize:16];
    cancelBtn.translatesAutoresizingMaskIntoConstraints = NO;
    [cancelBtn addTarget:self action:@selector(onCancel) forControlEvents:UIControlEventTouchUpInside];

    [botBar addSubview:manualBtn];
    [botBar addSubview:cancelBtn];
    [self.view addSubview:botBar];

    UILayoutGuide *safe = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [topBar.topAnchor constraintEqualToAnchor:self.view.topAnchor],
        [topBar.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [topBar.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [titleLbl.topAnchor constraintEqualToAnchor:safe.topAnchor constant:14],
        [titleLbl.leadingAnchor constraintEqualToAnchor:topBar.leadingAnchor constant:20],
        [titleLbl.trailingAnchor constraintEqualToAnchor:topBar.trailingAnchor constant:-20],
        [subLbl.topAnchor constraintEqualToAnchor:titleLbl.bottomAnchor constant:6],
        [subLbl.leadingAnchor constraintEqualToAnchor:topBar.leadingAnchor constant:20],
        [subLbl.trailingAnchor constraintEqualToAnchor:topBar.trailingAnchor constant:-20],
        [prog.topAnchor constraintEqualToAnchor:subLbl.bottomAnchor constant:10],
        [prog.leadingAnchor constraintEqualToAnchor:topBar.leadingAnchor constant:24],
        [prog.trailingAnchor constraintEqualToAnchor:topBar.trailingAnchor constant:-24],
        [prog.bottomAnchor constraintEqualToAnchor:topBar.bottomAnchor constant:-14],

        [reticle.centerXAnchor constraintEqualToAnchor:self.view.centerXAnchor],
        [reticle.centerYAnchor constraintEqualToAnchor:self.view.centerYAnchor],
        [reticle.widthAnchor constraintEqualToConstant:230],
        [reticle.heightAnchor constraintEqualToConstant:230],

        [botBar.bottomAnchor constraintEqualToAnchor:self.view.bottomAnchor],
        [botBar.leadingAnchor constraintEqualToAnchor:self.view.leadingAnchor],
        [botBar.trailingAnchor constraintEqualToAnchor:self.view.trailingAnchor],
        [manualBtn.topAnchor constraintEqualToAnchor:botBar.topAnchor constant:12],
        [manualBtn.leadingAnchor constraintEqualToAnchor:botBar.leadingAnchor constant:16],
        [manualBtn.bottomAnchor constraintEqualToAnchor:safe.bottomAnchor constant:-12],
        [cancelBtn.topAnchor constraintEqualToAnchor:botBar.topAnchor constant:12],
        [cancelBtn.leadingAnchor constraintEqualToAnchor:manualBtn.trailingAnchor constant:12],
        [cancelBtn.trailingAnchor constraintEqualToAnchor:botBar.trailingAnchor constant:-16],
        [cancelBtn.bottomAnchor constraintEqualToAnchor:safe.bottomAnchor constant:-12],
        [manualBtn.widthAnchor constraintEqualToAnchor:cancelBtn.widthAnchor],
    ]];

    [self checkCameraAndStart];
}

- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    if (self.preview) {
        self.preview.frame = self.view.bounds;
        AVCaptureConnection *conn = self.preview.connection;
        UIWindowScene *ws = self.view.window.windowScene;
        if (conn && ws && conn.isVideoOrientationSupported) {
            switch (ws.interfaceOrientation) {
                case UIInterfaceOrientationLandscapeLeft:
                    conn.videoOrientation = AVCaptureVideoOrientationLandscapeLeft;
                    break;
                case UIInterfaceOrientationLandscapeRight:
                    conn.videoOrientation = AVCaptureVideoOrientationLandscapeRight;
                    break;
                case UIInterfaceOrientationPortraitUpsideDown:
                    conn.videoOrientation = AVCaptureVideoOrientationPortraitUpsideDown;
                    break;
                default:
                    conn.videoOrientation = AVCaptureVideoOrientationPortrait;
                    break;
            }
        }
    }
}

- (void)checkCameraAndStart {
    AVCaptureDevice *dev = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
    if (!dev) {
        self.statusLabel.text = self.noCamText ?: @"No camera found. Use manual code below.";
        return;
    }
    AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (st == AVAuthorizationStatusAuthorized) {
        [self startSessionWithDevice:dev];
    } else if (st == AVAuthorizationStatusNotDetermined) {
        [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL granted) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (self.finished) return;
                if (granted) [self startSessionWithDevice:dev];
                else [self showDenied];
            });
        }];
    } else {
        [self showDenied];
    }
}

- (void)showDenied {
    self.statusLabel.text = self.deniedText ?: @"Camera permission denied. Use manual code below.";
}

- (void)startSessionWithDevice:(AVCaptureDevice *)dev {
    if (self.session || self.finished) return;
    NSError *err = nil;
    AVCaptureDeviceInput *input = [AVCaptureDeviceInput deviceInputWithDevice:dev error:&err];
    if (!input) {
        self.statusLabel.text = self.noCamText ?: @"Camera unavailable. Use manual code below.";
        return;
    }
    AVCaptureSession *sess = [AVCaptureSession new];
    if (![sess canAddInput:input]) {
        self.statusLabel.text = self.noCamText ?: @"Camera unavailable. Use manual code below.";
        return;
    }
    [sess addInput:input];

    AVCaptureMetadataOutput *out = [AVCaptureMetadataOutput new];
    if ([sess canAddOutput:out]) {
        [sess addOutput:out];
        [out setMetadataObjectsDelegate:self queue:dispatch_get_main_queue()];
        if ([out.availableMetadataObjectTypes containsObject:AVMetadataObjectTypeQRCode]) {
            out.metadataObjectTypes = @[AVMetadataObjectTypeQRCode];
        }
    }

    AVCaptureVideoPreviewLayer *layer = [AVCaptureVideoPreviewLayer layerWithSession:sess];
    layer.videoGravity = AVLayerVideoGravityResizeAspectFill;
    layer.frame = self.view.bounds;
    [self.view.layer insertSublayer:layer atIndex:0];
    self.preview = layer;
    self.session = sess;

    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        [sess startRunning];
    });
}

- (void)captureOutput:(AVCaptureOutput *)output
didOutputMetadataObjects:(NSArray<__kindof AVMetadataObject *> *)metadataObjects
       fromConnection:(AVCaptureConnection *)connection {
    if (self.finished) return;
    for (AVMetadataObject *obj in metadataObjects) {
        if (![obj.type isEqualToString:AVMetadataObjectTypeQRCode]) continue;
        AVMetadataMachineReadableCodeObject *codeObj = (AVMetadataMachineReadableCodeObject *)obj;
        NSString *val = codeObj.stringValue;
        if (val.length > 0) {
            if (self.onFrame) {
                char status_buf[256] = {0};
                float progress = 0.0f;
                int res = self.onFrame(val.UTF8String, status_buf, (int)sizeof(status_buf), &progress);
                if (res == 1) {
                    self.progressView.hidden = NO;
                    self.progressView.progress = progress;
                    if (status_buf[0] != '\0') {
                        self.statusLabel.text = [NSString stringWithUTF8String:status_buf];
                    }
                    return;
                }
                if (res == 2) {
                    self.progressView.hidden = NO;
                    self.progressView.progress = 1.0f;
                    self.statusLabel.text = @"Scan complete! Restoring backup...";
                    [self finishWithCode:@"__HOLO_OFFLINE_BACKUP__" manual:NO];
                    return;
                }
            }
            [self finishWithCode:val manual:NO];
            return;
        }
    }
}

- (void)onManual {
    [self finishWithCode:nil manual:YES];
}

- (void)onCancel {
    [self finishWithCode:nil manual:NO];
}

- (void)finishWithCode:(NSString *)code manual:(BOOL)manual {
    if (self.finished) return;
    self.finished = YES;
    AVCaptureSession *sess = self.session;
    self.session = nil;
    if (sess) {
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            [sess stopRunning];
        });
    }
    hqr_done_cb cb = self.done;
    NSString *copy = code ? [code copy] : nil;
    [self dismissViewControllerAnimated:YES completion:^{
        qr_current = nil;
        if (cb) cb(copy ? copy.UTF8String : NULL, manual ? 1 : 0);
    }];
}

@end

static UIViewController *qr_top_controller(void) {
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

int hqr_open(
    const char *title,
    const char *cancel,
    const char *manual,
    const char *no_cam,
    const char *denied,
    hqr_done_cb done,
    hqr_frame_cb on_frame
) {
    if (qr_current) return 0;
    UIViewController *top = qr_top_controller();
    if (!top) return 0;
    HoloQrScanner *vc = [HoloQrScanner new];
    if (title) vc.titleText = [NSString stringWithUTF8String:title];
    if (cancel) vc.cancelText = [NSString stringWithUTF8String:cancel];
    if (manual) vc.manualText = [NSString stringWithUTF8String:manual];
    if (no_cam) vc.noCamText = [NSString stringWithUTF8String:no_cam];
    if (denied) vc.deniedText = [NSString stringWithUTF8String:denied];
    vc.done = done;
    vc.onFrame = on_frame;
    vc.modalPresentationStyle = UIModalPresentationFullScreen;
    qr_current = vc;
    [top presentViewController:vc animated:YES completion:nil];
    return 1;
}
