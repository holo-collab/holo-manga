// Facts about the running app for the self-test (`--bench`, `--shot`): memory, heat, the device,
// whether MetalFX is there, and a picture of the screen. Read-only; nothing here changes anything.
#import <UIKit/UIKit.h>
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

void hp_bg_begin(void) {
    if (bg_task != 0) return;
    bg_task = [UIApplication.sharedApplication beginBackgroundTaskWithName:@"holo-work" expirationHandler:^{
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
