// The private library's lock: Face ID (or Touch ID) unlock with the vault's key kept in the keychain,
// and a cover over the app in the task switcher while the private library is open.
#import <LocalAuthentication/LocalAuthentication.h>
#import <Security/Security.h>
#import <UIKit/UIKit.h>
#include <stdatomic.h>
#include <stdbool.h>
#include <string.h>
#include <stdint.h>

typedef void (*hp_bio_cb)(int kind, const uint8_t *key, int len, const char *err);

static NSString *const kService = @"holo.private.vault";
static NSString *const kAccount = @"master-key";
static atomic_bool g_bio_busy = ATOMIC_VAR_INIT(false);

static NSDictionary *base_query(void) {
    return @{(__bridge id)kSecClass : (__bridge id)kSecClassGenericPassword, (__bridge id)kSecAttrService : kService, (__bridge id)kSecAttrAccount : kAccount};
}

// 1 when the phone can check a face or a finger now, else 0; `why` gets the system's words.
int hbio_can(char *why, size_t cap) {
    LAContext *c = [LAContext new];
    NSError *e = nil;
    BOOL ok = [c canEvaluatePolicy:LAPolicyDeviceOwnerAuthenticationWithBiometrics error:&e];
    strlcpy(why, ok ? "" : (e.localizedDescription ?: @"").UTF8String, cap);
    return ok ? 1 : 0;
}

// Returns the raw OSStatus from a non-interactive attributes lookup (0 = found,
// errSecInteractionNotAllowed = exists behind access control, errSecItemNotFound = absent).
int hbio_has_status(void) {
    LAContext *c = [LAContext new];
    c.interactionNotAllowed = YES;
    NSMutableDictionary *q = [base_query() mutableCopy];
    q[(__bridge id)kSecUseAuthenticationContext] = c;
    q[(__bridge id)kSecReturnAttributes] = @YES;
    return (int)SecItemCopyMatching((__bridge CFDictionaryRef)q, NULL);
}

// 1 when a key is kept (the system is asked not to show anything).
int hbio_has(void) {
    OSStatus s = (OSStatus)hbio_has_status();
    return (s == errSecSuccess || s == errSecInteractionNotAllowed) ? 1 : 0;
}

void hbio_clear(void) {
    SecItemDelete((__bridge CFDictionaryRef)base_query());
}

// Keeps the 32-byte key behind the face or finger (after one check). The answer comes through `cb`:
// kind 1 done, kind 0 with the reason.
void hbio_enroll(const uint8_t *key, int len, const char *reason, hp_bio_cb cb) {
    if (atomic_exchange(&g_bio_busy, true)) {
        return;
    }
    NSData *data = [NSData dataWithBytes:key length:len];
    NSString *prompt = [NSString stringWithUTF8String:reason];
    LAContext *c = [LAContext new];
    c.localizedFallbackTitle = @"";
    [c evaluatePolicy:LAPolicyDeviceOwnerAuthenticationWithBiometrics localizedReason:prompt reply:^(BOOL ok, NSError *e) {
        if (!ok) {
            atomic_store(&g_bio_busy, false);
            cb(0, NULL, 0, (e.localizedDescription ?: @"Not turned on").UTF8String);
            return;
        }
        CFErrorRef err = NULL;
        // Require real Face ID / Touch ID (`BiometryAny` — never falls back to passcode or
        // unlocks silently) without wiping the vault key across TestFlight updates or
        // Face ID model/appearance updates (unlike `BiometryCurrentSet`).
        SecAccessControlRef ac = SecAccessControlCreateWithFlags(NULL, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, kSecAccessControlBiometryAny, &err);
        if (!ac) {
            atomic_store(&g_bio_busy, false);
            cb(0, NULL, 0, "This phone can't keep the key behind a face or finger");
            if (err) CFRelease(err);
            return;
        }
        hbio_clear();
        NSMutableDictionary *q = [base_query() mutableCopy];
        q[(__bridge id)kSecValueData] = data;
        q[(__bridge id)kSecAttrAccessControl] = (__bridge id)ac;
        q[(__bridge id)kSecUseAuthenticationContext] = c;
        OSStatus s = SecItemAdd((__bridge CFDictionaryRef)q, NULL);
        CFRelease(ac);
        atomic_store(&g_bio_busy, false);
        if (s == errSecSuccess) cb(1, NULL, 0, "");
        else {
            char buf[80];
            snprintf(buf, sizeof buf, "The key could not be kept (%d)", (int)s);
            cb(0, NULL, 0, buf);
        }
    }];
}

// Asks for the face or finger and gives the key back: kind 2 with the key; kind 3 with words when
// the user cancelled or fell back to password; kind 4 when the saved keychain entry is gone/invalidated.
void hbio_unlock(const char *reason, hp_bio_cb cb) {
    if (atomic_exchange(&g_bio_busy, true)) {
        return;
    }
    NSString *prompt = [NSString stringWithUTF8String:reason];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        LAContext *ctx = [LAContext new];
        ctx.localizedReason = prompt;
        ctx.localizedFallbackTitle = @"Use Password";
        NSMutableDictionary *q = [base_query() mutableCopy];
        q[(__bridge id)kSecReturnData] = @YES;
        q[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;
        q[(__bridge id)kSecUseAuthenticationContext] = ctx;
        CFTypeRef out = NULL;
        OSStatus s = SecItemCopyMatching((__bridge CFDictionaryRef)q, &out);
        atomic_store(&g_bio_busy, false);
        if (s == errSecSuccess && out) {
            NSData *d = (__bridge_transfer NSData *)out;
            cb(2, d.bytes, (int)d.length, "");
        } else if (s == errSecUserCanceled || s == errSecAuthFailed || s == errSecInteractionNotAllowed) {
            cb(3, NULL, 0, "Unlock with password");
        } else if (s == errSecItemNotFound) {
            cb(4, NULL, 0, "Biometric unlock is no longer set up. Unlock with password");
        } else {
            char buf[80];
            snprintf(buf, sizeof buf, "Unlock with password (%d)", (int)s);
            cb(3, NULL, 0, buf);
        }
    });
}

// ---- the cover in the task switcher ----
static BOOL g_secure = NO;
static UIView *g_cover = nil;

static UIWindow *key_window(void) {
    for (UIScene *sc in UIApplication.sharedApplication.connectedScenes) {
        if (![sc isKindOfClass:[UIWindowScene class]]) continue;
        for (UIWindow *w in ((UIWindowScene *)sc).windows) if (w.isKeyWindow) return w;
        UIWindow *first = ((UIWindowScene *)sc).windows.firstObject;
        if (first) return first;
    }
    return nil;
}

static void cover_on(void) {
    if (!g_secure || g_cover) return;
    UIWindow *w = key_window();
    if (!w) return;
    g_cover = [[UIView alloc] initWithFrame:w.bounds];
    g_cover.backgroundColor = UIColor.blackColor;
    g_cover.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
    [w addSubview:g_cover];
}

static void cover_off(void) {
    [g_cover removeFromSuperview];
    g_cover = nil;
}

// While `on`, the app's window is covered whenever the app is not the active one (the task switcher shows the cover).
void hs_secure(int on) {
    dispatch_async(dispatch_get_main_queue(), ^{
        static BOOL watching = NO;
        if (!watching) {
            watching = YES;
            NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
            [nc addObserverForName:UIApplicationWillResignActiveNotification object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) { cover_on(); }];
            [nc addObserverForName:UIApplicationDidBecomeActiveNotification object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *n) { cover_off(); }];
        }
        g_secure = on != 0;
        if (!g_secure) cover_off();
    });
}

// Test aid: puts the cover on as the switcher would; 1 when it is there. `hs_test_cover(0)` takes it off.
int hs_test_cover(int on) {
    __block int r = 0;
    void (^f)(void) = ^{
        if (on) { BOOL was = g_secure; g_secure = YES; cover_on(); g_secure = was; r = g_cover != nil; } else { cover_off(); r = 1; }
    };
    if ([NSThread isMainThread]) f(); else dispatch_sync(dispatch_get_main_queue(), f);
    return r;
}
