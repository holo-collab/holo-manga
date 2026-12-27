// Facts about the running app for the self-test (`--bench`, `--shot`): memory, heat, the device,
// whether MetalFX is there, and a picture of the screen. Read-only; nothing here changes anything.
#import <UIKit/UIKit.h>
#import <CoreText/CoreText.h>
#import <Metal/Metal.h>
#import <os/proc.h>
#import <mach/mach.h>
#import <objc/message.h>
#include <sys/sysctl.h>
#include <sys/time.h>
#include <string.h>

uint64_t hp_footprint(void) {
    task_vm_info_data_t i;
    mach_msg_type_number_t c = TASK_VM_INFO_COUNT;
    if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&i, &c) != KERN_SUCCESS) return 0;
    return i.phys_footprint;
}

// Bytes the app may still take before the system ends it.
uint64_t hp_available(void) {
    return os_proc_available_memory();
}

// 0 nominal, 1 fair, 2 serious, 3 critical
int hp_thermal(void) {
    return (int)NSProcessInfo.processInfo.thermalState;
}

int hp_low_power_mode(void) {
    return NSProcessInfo.processInfo.isLowPowerModeEnabled ? 1 : 0;
}

// Seconds since this process started.
double hp_age_s(void) {
    int mib[4] = {CTL_KERN, KERN_PROC, KERN_PROC_PID, getpid()};
    struct kinfo_proc kp;
    size_t sz = sizeof(kp);
    if (sysctl(mib, 4, &kp, &sz, NULL, 0) != 0) return -1;
    struct timeval now;
    gettimeofday(&now, NULL);
    struct timeval st = kp.kp_proc.p_un.__p_starttime;
    return (double)(now.tv_sec - st.tv_sec) + (double)(now.tv_usec - st.tv_usec) / 1e6;
}

// "iPhone14,2 iOS 26.6.2 ram 5.7 GB cores 6" (no names, no ids)
void hp_info(char *dst, size_t cap) {
    char machine[64] = "?";
    size_t sz = sizeof(machine);
    sysctlbyname("hw.machine", machine, &sz, NULL, 0);
    NSString *s = [NSString stringWithFormat:@"%s %@ %@ ram %.1f GB cores %d", machine, UIDevice.currentDevice.systemName, UIDevice.currentDevice.systemVersion, NSProcessInfo.processInfo.physicalMemory / 1073741824.0, (int)NSProcessInfo.processInfo.activeProcessorCount];
    strlcpy(dst, s.UTF8String, cap);
}

// Friendly local device name (e.g. "iPhone" / "iPad" / user's device name) for Statistics & sync.
void hp_device_name(char *dst, size_t cap) {
    NSString *name = UIDevice.currentDevice.name;
    if (!name || name.length == 0) name = UIDevice.currentDevice.model;
    if (!name || name.length == 0) name = @"iPhone";
    strlcpy(dst, name.UTF8String, cap);
}

// Resolves an Apple system font's on-disk path via CoreText so our GPU font atlas
// can memory-map Apple's built-in San Francisco / Hiragino / PingFang / AppleSDGothicNeo
// without bundling multi-megabyte .ttf files inside HoloManga.app.
// Pass "__system__" for the system UI font (SF Pro) or a PostScript name like "HiraginoSans-W3".
int hp_sys_font_path(const char *query, char *dst, size_t cap) {
    if (!query || !dst || cap == 0) return 0;
    dst[0] = '\0';
    CTFontRef font = NULL;
    if (strcmp(query, "__system__") == 0) {
        font = CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, 16.0, NULL);
    } else {
        CFStringRef name = CFStringCreateWithCString(kCFAllocatorDefault, query, kCFStringEncodingUTF8);
        if (name) {
            font = CTFontCreateWithName(name, 16.0, NULL);
            CFRelease(name);
        }
    }
    if (!font) return 0;
    CFURLRef url = (CFURLRef)CTFontCopyAttribute(font, kCTFontURLAttribute);
    CFRelease(font);
    if (!url) return 0;
    Boolean ok = CFURLGetFileSystemRepresentation(url, true, (UInt8 *)dst, (CFIndex)cap);
    CFRelease(url);
    return (ok && dst[0] != '\0') ? 1 : 0;
}

// MetalFX's spatial scaler answers for this chip (the framework is looked up at run time: the Simulator has none).
int hp_metalfx_supported(void) {
    Class c = NSClassFromString(@"MTLFXSpatialScalerDescriptor");
    if (!c) return -1;
    id<MTLDevice> dev = nil;
    extern id MTLCreateSystemDefaultDevice(void);
    dev = MTLCreateSystemDefaultDevice();
    if (!dev) return 0;
    return ((BOOL(*)(Class, SEL, id))objc_msgSend)(c, NSSelectorFromString(@"supportsDevice:"), dev) ? 1 : 0;
}

// The screen as a PNG file (main thread).
int hp_screenshot(const char *path) {
    UIWindow *win = nil;
    for (UIScene *sc in UIApplication.sharedApplication.connectedScenes) {
        if (![sc isKindOfClass:[UIWindowScene class]]) continue;
        for (UIWindow *w in ((UIWindowScene *)sc).windows) {
            if (w.isKeyWindow) win = w;
        }
    }
    if (!win) return 0;
    UIGraphicsImageRenderer *r = [[UIGraphicsImageRenderer alloc] initWithBounds:win.bounds];
    UIImage *img = [r imageWithActions:^(UIGraphicsImageRendererContext *ctx) {
        [win drawViewHierarchyInRect:win.bounds afterScreenUpdates:YES];
    }];
    NSData *d = UIImagePNGRepresentation(img);
    return d && [d writeToFile:[NSString stringWithUTF8String:path] atomically:YES] ? 1 : 0;
}

// Extra time to finish a download or a library check when the app is sent to the background
// (the system gives some seconds; the graphics chip is NOT usable meanwhile).
static UIBackgroundTaskIdentifier bg_task = 0;

void hp_bg_begin(void (*on_expire)(void)) {
    if (bg_task != 0) return;
    bg_task = [UIApplication.sharedApplication beginBackgroundTaskWithName:@"holo-work" expirationHandler:^{
        if (on_expire) {
            if ([NSThread isMainThread]) {
                on_expire();
            } else {
                dispatch_sync(dispatch_get_main_queue(), ^{ on_expire(); });
            }
        }
        UIBackgroundTaskIdentifier t = bg_task;
        bg_task = 0;
        [UIApplication.sharedApplication endBackgroundTask:t];
    }];
}

void hp_bg_end(void) {
    if (bg_task == 0) return;
    UIBackgroundTaskIdentifier t = bg_task;
    bg_task = 0;
    [UIApplication.sharedApplication endBackgroundTask:t];
}

// The player's brightness gesture: the screen's brightness is the phone's own setting, so the level the person had is
// kept (in memory and in a small file, so an app that is ended mid-gesture can still put it back on the next launch)
// and put back when the player closes, the app leaves the front, or the app starts and finds the file.
// `f` < 0 puts it back.
static float g_bright_orig = -1;

static NSString *bright_file(void) {
    NSString *dir = NSSearchPathForDirectoriesInDomains(NSApplicationSupportDirectory, NSUserDomainMask, YES).firstObject;
    [[NSFileManager defaultManager] createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
    return [dir stringByAppendingPathComponent:@"brightness-saved.txt"];
}

static void bright_put_back(void) {
    if (g_bright_orig >= 0) UIScreen.mainScreen.brightness = g_bright_orig;
    g_bright_orig = -1;
    [[NSFileManager defaultManager] removeItemAtPath:bright_file() error:nil];
}

void hp_brightness(float f) {
    dispatch_async(dispatch_get_main_queue(), ^{
        UIScreen *s = UIScreen.mainScreen;
        if (f < 0) {
            bright_put_back();
            return;
        }
        if (g_bright_orig < 0) {
            g_bright_orig = s.brightness;
            [[NSString stringWithFormat:@"%f", g_bright_orig] writeToFile:bright_file() atomically:YES encoding:NSUTF8StringEncoding error:nil];
        }
        s.brightness = f > 1 ? 1 : (f < 0.02 ? 0.02 : f);
    });
}

// At start: a level saved by an earlier run that was ended before it could put it back is put back now. Returns it,
// or -1 when nothing was saved (then nothing is touched). Main thread.
float hp_brightness_restore_saved(void) {
    if (![NSThread isMainThread]) {
        __block float r = -1;
        dispatch_sync(dispatch_get_main_queue(), ^{ r = hp_brightness_restore_saved(); });
        return r;
    }
    NSString *t = [NSString stringWithContentsOfFile:bright_file() encoding:NSUTF8StringEncoding error:nil];
    if (!t.length) return -1;
    float v = t.floatValue;
    [[NSFileManager defaultManager] removeItemAtPath:bright_file() error:nil];
    if (v <= 0 || v > 1) return -1;
    UIScreen.mainScreen.brightness = v;
    return v;
}

// A sheet with text the person can select and copy (title, body), over the app's window.
void hp_show_text(const char *title, const char *body) {
    NSString *t = [NSString stringWithUTF8String:title], *b = [NSString stringWithUTF8String:body];
    dispatch_async(dispatch_get_main_queue(), ^{
        UIWindow *win = nil;
        for (UIScene *sc in UIApplication.sharedApplication.connectedScenes) {
            if ([sc isKindOfClass:[UIWindowScene class]]) { win = ((UIWindowScene *)sc).windows.firstObject; if (win) break; }
        }
        UIViewController *root = win.rootViewController;
        while (root.presentedViewController) root = root.presentedViewController;
        if (!root) return;
        UIViewController *vc = [UIViewController new];
        vc.title = t;
        vc.view.backgroundColor = UIColor.systemBackgroundColor;
        UITextView *tv = [[UITextView alloc] initWithFrame:vc.view.bounds];
        tv.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        tv.editable = NO;
        tv.selectable = YES;
        tv.font = [UIFont preferredFontForTextStyle:UIFontTextStyleBody];
        tv.textContainerInset = UIEdgeInsetsMake(16, 16, 16, 16);
        tv.text = b;
        [vc.view addSubview:tv];
        UINavigationController *nav = [[UINavigationController alloc] initWithRootViewController:vc];
        vc.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemDone target:nil action:nil];
        vc.navigationItem.rightBarButtonItem.primaryAction = [UIAction actionWithHandler:^(UIAction *a) { [nav dismissViewControllerAnimated:YES completion:nil]; }];
        [root presentViewController:nav animated:YES completion:nil];
    });
}

// One HTTPS GET with a pooled system client (HTTP/2 for DoH on a low-power Utility queue).
// Fills `out` (up to `cap` bytes) and returns the length, or -1 on any failure.
long hp_https_get(const char *url, const char *accept, unsigned char *out, long cap) {
    static NSURLSession *g_doh_session = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        NSURLSessionConfiguration *c = [NSURLSessionConfiguration ephemeralSessionConfiguration];
        c.HTTPShouldSetCookies = NO;
        c.URLCache = nil;
        c.timeoutIntervalForRequest = 6;
        c.timeoutIntervalForResource = 8;
        NSOperationQueue *q = [NSOperationQueue new];
        q.qualityOfService = NSQualityOfServiceUtility;
        q.maxConcurrentOperationCount = 1;
        g_doh_session = [NSURLSession sessionWithConfiguration:c delegate:nil delegateQueue:q];
    });
    NSURL *u = [NSURL URLWithString:[NSString stringWithUTF8String:url]];
    if (!u) return -1;
    NSMutableURLRequest *r = [NSMutableURLRequest requestWithURL:u cachePolicy:NSURLRequestReloadIgnoringLocalCacheData timeoutInterval:6];
    [r setValue:[NSString stringWithUTF8String:accept] forHTTPHeaderField:@"accept"];
    __block long n = -1;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [[g_doh_session dataTaskWithRequest:r completionHandler:^(NSData *d, NSURLResponse *resp, NSError *e) {
        NSHTTPURLResponse *h = (NSHTTPURLResponse *)resp;
        if (!e && d && [h isKindOfClass:[NSHTTPURLResponse class]] && h.statusCode == 200 && (long)d.length <= cap) {
            memcpy(out, d.bytes, d.length);
            n = (long)d.length;
        }
        dispatch_semaphore_signal(sem);
    }] resume];
    dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_SEC));
    return n;
}

// What the screen's brightness is now (0..1): for the self-test's log.
float hp_brightness_now(void) {
    return (float)UIScreen.mainScreen.brightness;
}
