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
// 0 = BGProcessingTask (.update), 1 = BGProcessingTask (.backup), 2 = BGAppRefreshTask (.refresh).
static BGTask *g_task[3] = {nil, nil, nil};
// iOS 26+ user-initiated BGContinuedProcessingTask (.update.continue.<seq>).
static uint64_t g_cont_seq = 0;
static uint64_t g_cont_active_seq = 0;
static NSString *g_cont_pending_id = nil;
static BGTask *g_continued_task = nil;
static int64_t g_cont_total = 1;
static int64_t g_cont_done = 0;
static NSString *g_cont_title = nil;
static NSString *g_cont_subtitle = nil;

static dispatch_queue_t hb_bg_submit_queue(void) {
    static dispatch_queue_t q = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
        q = dispatch_queue_create("hb.bg.submit", attr);
    });
    return q;
}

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
    NSString *suffix = kind == 0 ? @".update" : (kind == 1 ? @".backup" : @".refresh");
    return [NSBundle.mainBundle.bundleIdentifier stringByAppendingString:suffix];
}

// Registers the fixed task names (.update, .backup, .refresh). Must run before the app finishes launching.
void hb_register(hb_cb cb) {
    g_cb = cb;
    if (!g_note_delegate) {
        g_note_delegate = [HoloNoteDelegate new];
        UNUserNotificationCenter.currentNotificationCenter.delegate = g_note_delegate;
    }
    for (int k = 0; k < 3; k++) {
        int kind = k;
        BOOL ok = [BGTaskScheduler.sharedScheduler registerForTaskWithIdentifier:task_id(kind) usingQueue:dispatch_get_main_queue() launchHandler:^(BGTask *t) {
            g_task[kind] = t;
            t.expirationHandler = ^{ if (g_cb) g_cb(kind + 10); };
            if (g_cb) g_cb(kind);
        }];
        (void)ok;
    }
}

// Asks the system to run task `kind` (0 library update processing, 1 backup processing, 2 app refresh)
// no earlier than `secs` from now. Returns 0 when accepted, or 1000 + error.code when refused.
int hb_schedule(int kind, double secs, int power) {
    if (kind < 0 || kind > 2) return -1;
    [BGTaskScheduler.sharedScheduler cancelTaskRequestWithIdentifier:task_id(kind)];
    BGTaskRequest *r = nil;
    if (kind == 2) {
        BGAppRefreshTaskRequest *req = [[BGAppRefreshTaskRequest alloc] initWithIdentifier:task_id(kind)];
        req.earliestBeginDate = [NSDate dateWithTimeIntervalSinceNow:secs];
        r = req;
    } else {
        BGProcessingTaskRequest *req = [[BGProcessingTaskRequest alloc] initWithIdentifier:task_id(kind)];
        req.requiresNetworkConnectivity = kind == 0;
        req.requiresExternalPower = power != 0;
        req.earliestBeginDate = [NSDate dateWithTimeIntervalSinceNow:secs];
        r = req;
    }
    NSError *e = nil;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    BOOL ok = [BGTaskScheduler.sharedScheduler submitTaskRequest:r error:&e];
#pragma clang diagnostic pop
    if (ok) return 0;
    return (int)(1000 + e.code);
}

void hb_cancel(int kind) {
    if (kind < 0 || kind > 2) return;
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
    if (kind < 0 || kind > 2) return;
    BGTask *t = g_task[kind];
    g_task[kind] = nil;
    if (t) [t setTaskCompletedWithSuccess:ok != 0];
}

// Ends any active or pending iOS 26+ BGContinuedProcessingTask cleanly.
void hb_continue_end(int ok) {
    g_cont_active_seq++;
    g_cont_title = nil;
    g_cont_subtitle = nil;
    if (g_continued_task) {
        BGTask *t = g_continued_task;
        g_continued_task = nil;
        g_cont_pending_id = nil;
        NSLog(@"[BGContinued] ending active task (ok=%d)", ok);
        [t setTaskCompletedWithSuccess:ok != 0];
    } else if (g_cont_pending_id) {
        NSString *pid = g_cont_pending_id;
        g_cont_pending_id = nil;
        NSLog(@"[BGContinued] cancelling pending request %@", pid);
        [BGTaskScheduler.sharedScheduler cancelTaskRequestWithIdentifier:pid];
    }
}

// iOS 26+: starts a user-initiated BGContinuedProcessingTask so a foreground library update keeps
// running for minutes after the user switches apps, with Live Activity / Dynamic Island progress.
// Returns 0 on success (or async submission queued on iOS 27+), -1 on iOS < 26, -2 if registration
// failed, or 1000 + error.code if iOS declined synchronous submission.
int hb_continue_begin(const char *title, const char *subtitle, int total) {
#if defined(__IPHONE_26_0)
    if (@available(iOS 26.0, *)) {
        hb_continue_end(1);
        uint64_t seq = ++g_cont_seq;
        g_cont_active_seq = seq;
        g_cont_total = total > 0 ? total : 1;
        g_cont_done = 0;

        NSString *ident = [NSString stringWithFormat:@"%@.update.continue.%llu", NSBundle.mainBundle.bundleIdentifier, (unsigned long long)seq];
        NSString *nsTitle = (title && title[0]) ? [NSString stringWithUTF8String:title] : @"Updating library";
        NSString *nsSub = (subtitle && subtitle[0]) ? [NSString stringWithUTF8String:subtitle] : @"Checking...";
        g_cont_title = [nsTitle copy];
        g_cont_subtitle = [nsSub copy];

        BOOL reg = [BGTaskScheduler.sharedScheduler registerForTaskWithIdentifier:ident usingQueue:dispatch_get_main_queue() launchHandler:^(BGTask *task) {
            if (seq != g_cont_active_seq) {
                [task setTaskCompletedWithSuccess:YES];
                return;
            }
            g_cont_pending_id = nil;
            g_continued_task = task;
            if ([task isKindOfClass:[BGContinuedProcessingTask class]]) {
                BGContinuedProcessingTask *ct = (BGContinuedProcessingTask *)task;
                ct.progress.totalUnitCount = g_cont_total > 0 ? g_cont_total : 1;
                ct.progress.completedUnitCount = g_cont_done < ct.progress.totalUnitCount ? g_cont_done : ct.progress.totalUnitCount;
                [ct updateTitle:(g_cont_title ?: @"Updating library") subtitle:(g_cont_subtitle ?: @"")];
            }
            NSLog(@"[BGContinued] launchHandler fired for %@ (%lld/%lld)", ident, (long long)g_cont_done, (long long)g_cont_total);
            task.expirationHandler = ^{
                if (seq == g_cont_active_seq && g_cb) {
                    NSLog(@"[BGContinued] expirationHandler fired for %@", ident);
                    g_cb(13);
                } else {
                    [task setTaskCompletedWithSuccess:NO];
                }
            };
            if (g_cb) g_cb(3);
        }];
        if (!reg) {
            NSLog(@"[BGContinued] registerForTaskWithIdentifier FAILED for %@", ident);
            g_cont_title = nil;
            g_cont_subtitle = nil;
            return -2;
        }

        BGContinuedProcessingTaskRequest *req = [[BGContinuedProcessingTaskRequest alloc] initWithIdentifier:ident title:nsTitle subtitle:nsSub];
        req.strategy = BGContinuedProcessingTaskRequestSubmissionStrategyQueue;
        g_cont_pending_id = ident;
#if defined(__IPHONE_27_0)
        if (@available(iOS 27.0, *)) {
            dispatch_async(hb_bg_submit_queue(), ^{
                [BGTaskScheduler.sharedScheduler submitTaskRequest:req completionHandler:^(NSError * _Nullable err) {
                    if (err) {
                        NSLog(@"[BGContinued] submitTaskRequest FAILED for %@: domain=%@ code=%ld desc=%@",
                              ident, err.domain, (long)err.code, err.localizedDescription);
                        dispatch_async(dispatch_get_main_queue(), ^{
                            if (seq == g_cont_active_seq) {
                                g_cont_pending_id = nil;
                                g_cont_active_seq++;
                                if (g_cb) g_cb(14);
                            }
                        });
                    } else {
                        NSLog(@"[BGContinued] submitTaskRequest SUCCEEDED for %@", ident);
                    }
                }];
            });
            return 0;
        }
#endif
        NSError *e = nil;
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        BOOL ok = [BGTaskScheduler.sharedScheduler submitTaskRequest:req error:&e];
#pragma clang diagnostic pop
        if (!ok) {
            NSLog(@"[BGContinued] submitTaskRequest FAILED for %@: domain=%@ code=%ld desc=%@",
                  ident, e.domain, (long)e.code, e.localizedDescription);
            g_cont_pending_id = nil;
            g_cont_active_seq++;
            g_cont_title = nil;
            g_cont_subtitle = nil;
            return (int)(1000 + e.code);
        }
        NSLog(@"[BGContinued] submitTaskRequest SUCCEEDED (sync) for %@", ident);
        return 0;
    }
#endif
    (void)title;
    (void)subtitle;
    (void)total;
    return -1;
}

void hb_continue_progress(int done, int total, const char *title, const char *subtitle) {
    g_cont_done = done >= 0 ? done : 0;
    g_cont_total = total > 0 ? total : 1;
    NSString *nsTitle = (title && title[0]) ? [NSString stringWithUTF8String:title] : @"Updating library";
    NSString *nsSub = (subtitle && subtitle[0]) ? [NSString stringWithUTF8String:subtitle] : @"";
    g_cont_title = [nsTitle copy];
    g_cont_subtitle = [nsSub copy];
#if defined(__IPHONE_26_0)
    if (@available(iOS 26.0, *)) {
        if (g_continued_task && [g_continued_task isKindOfClass:[BGContinuedProcessingTask class]]) {
            BGContinuedProcessingTask *ct = (BGContinuedProcessingTask *)g_continued_task;
            ct.progress.totalUnitCount = g_cont_total;
            ct.progress.completedUnitCount = g_cont_done <= g_cont_total ? g_cont_done : g_cont_total;
            [ct updateTitle:g_cont_title subtitle:g_cont_subtitle];
        }
    }
#else
    (void)title;
    (void)subtitle;
#endif
}

int hb_continue_active(void) {
    return g_continued_task != nil ? 1 : 0;
}

// 1 when the phone's route is a metered one (mobile data), 0 when not, -1 when it could not be told.
int hb_metered(void) {
    __block int r = -1;
    dispatch_semaphore_t s = dispatch_semaphore_create(0);
    nw_path_monitor_t m = nw_path_monitor_create();
    dispatch_queue_attr_t pattr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_UTILITY, 0);
    nw_path_monitor_set_queue(m, dispatch_queue_create("hb.path", pattr));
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
