// Notifications and the system's background tasks. A notification is posted as soon as it is asked
// for (the system shows it only while the app is not in front). A background task is a request the
// system may run later, when it decides to (power, network, how the phone is used): the app can
// ask, it cannot make it happen. The two task names are the app's identifier plus ".update" and ".backup".
#import <BackgroundTasks/BackgroundTasks.h>
#import <Network/Network.h>
#import <UIKit/UIKit.h>
#import <UserNotifications/UserNotifications.h>
#include <string.h>
#include <stdint.h>

typedef void (*hb_cb)(int kind);
static hb_cb g_cb = NULL;
static BGTask *g_task[2] = {nil, nil};

@interface HoloNoteDelegate : NSObject <UNUserNotificationCenterDelegate>
@end

@implementation HoloNoteDelegate
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
       willPresentNotification:(UNNotification *)notification
         withCompletionHandler:(void (^)(UNNotificationPresentationOptions))completionHandler {
    BOOL quiet = [notification.request.content.userInfo[@"quiet"] boolValue];
    if (quiet) {
        completionHandler(UNNotificationPresentationOptionList);
    } else {
        completionHandler(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList | UNNotificationPresentationOptionSound);
    }
}
@end

static HoloNoteDelegate *g_note_delegate = nil;

static NSString *task_id(int kind) {
    return [NSBundle.mainBundle.bundleIdentifier stringByAppendingString:kind == 0 ? @".update" : @".backup"];
}

// Registers the two task names. Must run before the app finishes launching.
void hb_register(hb_cb cb) {
    g_cb = cb;
    if (!g_note_delegate) {
        g_note_delegate = [HoloNoteDelegate new];
        UNUserNotificationCenter.currentNotificationCenter.delegate = g_note_delegate;
    }
    for (int k = 0; k < 2; k++) {
        int kind = k;
        BOOL ok = [BGTaskScheduler.sharedScheduler registerForTaskWithIdentifier:task_id(kind) usingQueue:dispatch_get_main_queue() launchHandler:^(BGTask *t) {
            g_task[kind] = t;
            t.expirationHandler = ^{ if (g_cb) g_cb(kind + 10); };
            if (g_cb) g_cb(kind);
        }];
        (void)ok;
    }
}

// Asks the system to run task `kind` (0 library update, 1 backup) no earlier than `secs` from now.
// Returns 0 when it was accepted, or the system's error code (+1000) when it was not.
int hb_schedule(int kind, double secs, int power) {
    [BGTaskScheduler.sharedScheduler cancelTaskRequestWithIdentifier:task_id(kind)];
    BGProcessingTaskRequest *r = [[BGProcessingTaskRequest alloc] initWithIdentifier:task_id(kind)];
    r.requiresNetworkConnectivity = kind == 0;
    r.requiresExternalPower = power != 0;
    r.earliestBeginDate = [NSDate dateWithTimeIntervalSinceNow:secs];
    NSError *e = nil;
    if ([BGTaskScheduler.sharedScheduler submitTaskRequest:r error:&e]) return 0;
    return (int)(1000 + e.code);
}

void hb_cancel(int kind) {
    [BGTaskScheduler.sharedScheduler cancelTaskRequestWithIdentifier:task_id(kind)];
}

// How many task requests the system holds for the app (for the log).
int hb_pending(void) {
    __block int n = 0;
    dispatch_semaphore_t s = dispatch_semaphore_create(0);
    [BGTaskScheduler.sharedScheduler getPendingTaskRequestsWithCompletionHandler:^(NSArray<BGTaskRequest *> *rs) { n = (int)rs.count; dispatch_semaphore_signal(s); }];
    dispatch_semaphore_wait(s, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
    return n;
}

// Tells the system the task is over.
void hb_finish(int kind, int ok) {
    BGTask *t = g_task[kind];
    g_task[kind] = nil;
    if (t) [t setTaskCompletedWithSuccess:ok != 0];
}

// 1 when the phone's route is a metered one (mobile data), 0 when not, -1 when it could not be told.
int hb_metered(void) {
    __block int r = -1;
    dispatch_semaphore_t s = dispatch_semaphore_create(0);
    nw_path_monitor_t m = nw_path_monitor_create();
    nw_path_monitor_set_queue(m, dispatch_queue_create("hb.path", DISPATCH_QUEUE_SERIAL));
    nw_path_monitor_set_update_handler(m, ^(nw_path_t p) {
        if (r == -1) {
            r = nw_path_is_expensive(p) ? 1 : 0;
            dispatch_semaphore_signal(s);
        }
    });
    nw_path_monitor_start(m);
    dispatch_semaphore_wait(s, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
    nw_path_monitor_cancel(m);
    return r;
}

// Runs `f` on the main thread, later.
void hb_main_async(void (*f)(void)) {
    dispatch_async(dispatch_get_main_queue(), ^{ f(); });
}

// 0 not asked yet, 1 denied, 2 allowed (also provisional and ephemeral), -1 not known yet.
int hn_status(void) {
    __block int r = -1;
    dispatch_semaphore_t s = dispatch_semaphore_create(0);
    [UNUserNotificationCenter.currentNotificationCenter getNotificationSettingsWithCompletionHandler:^(UNNotificationSettings *st) {
        switch (st.authorizationStatus) {
            case UNAuthorizationStatusNotDetermined: r = 0; break;
            case UNAuthorizationStatusDenied: r = 1; break;
            default: r = 2;
        }
        dispatch_semaphore_signal(s);
    }];
    dispatch_semaphore_wait(s, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
    return r;
}

// Asks the person once (the system shows its own question; it does not ask again after an answer).
void hn_ask(void) {
    [UNUserNotificationCenter.currentNotificationCenter requestAuthorizationWithOptions:(UNAuthorizationOptionAlert | UNAuthorizationOptionSound) completionHandler:^(BOOL granted, NSError *e) {}];
}

// Posts (or replaces, same `id`) a notification now.
void hn_post(const char *id, const char *title, const char *body) {
    UNMutableNotificationContent *c = [UNMutableNotificationContent new];
    c.title = [NSString stringWithUTF8String:title];
    c.body = [NSString stringWithUTF8String:body];
    c.sound = UNNotificationSound.defaultSound;
    UNNotificationRequest *r = [UNNotificationRequest requestWithIdentifier:[NSString stringWithUTF8String:id] content:c trigger:nil];
    [UNUserNotificationCenter.currentNotificationCenter addNotificationRequest:r withCompletionHandler:nil];
}

// Posts (or replaces, same `id`) a silent progress notification in Notification Center.
void hn_post_quiet(const char *id, const char *title, const char *body) {
    UNMutableNotificationContent *c = [UNMutableNotificationContent new];
    c.title = [NSString stringWithUTF8String:title];
    c.body = [NSString stringWithUTF8String:body];
    c.sound = nil;
    c.userInfo = @{@"quiet" : @YES};
    if (@available(iOS 15.0, *)) {
        c.interruptionLevel = UNNotificationInterruptionLevelPassive;
    }
    UNNotificationRequest *r = [UNNotificationRequest requestWithIdentifier:[NSString stringWithUTF8String:id] content:c trigger:nil];
    [UNUserNotificationCenter.currentNotificationCenter addNotificationRequest:r withCompletionHandler:nil];
}

void hn_remove(const char *id) {
    NSArray *ids = @[ [NSString stringWithUTF8String:id] ];
    [UNUserNotificationCenter.currentNotificationCenter removeDeliveredNotificationsWithIdentifiers:ids];
    [UNUserNotificationCenter.currentNotificationCenter removePendingNotificationRequestsWithIdentifiers:ids];
}
