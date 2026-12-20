// Runtime-safe iOS 27.1+ iPhone Duo support:
// - `UIHingeInteraction` (public UIKit API) for fold/unfold posture & angle updates
// - `UITraitCollection.verticalBarEdge` (public UIKit API) for Cover Screen vertical bar edge
// - `UIViewController.setNeedsUpdateOfVerticalBarConfiguration` for fullscreen video player
//
// Uses `NSClassFromString` / `respondsToSelector:` so builds link cleanly on any SDK
// and degrade gracefully to no-ops on iOS < 27.1 and non-foldable devices.

#import <UIKit/UIKit.h>
#import <objc/message.h>
#include <stdatomic.h>
#include <stdint.h>

// -1 = no hinge / non-foldable, 0 = Unknown, 1 = Closed, 2 = PartiallyOpen, 3 = FullyOpen
static atomic_int g_hinge_status = -1;
static atomic_uint_least64_t g_hinge_angle_bits = 0;

static void store_angle(double a) {
    uint64_t bits = 0;
    __builtin_memcpy(&bits, &a, sizeof(bits));
    atomic_store_explicit(&g_hinge_angle_bits, bits, memory_order_release);
}

static double load_angle(void) {
    uint64_t bits = atomic_load_explicit(&g_hinge_angle_bits, memory_order_acquire);
    double a = 0.0;
    __builtin_memcpy(&a, &bits, sizeof(a));
    return a;
}

typedef void (*hp_change_cb)(void);

void hp_hinge_attach(void *view_ptr, hp_change_cb on_change) {
    if (!view_ptr) return;
    UIView *view = (__bridge UIView *)view_ptr;

    // 1. Observe UIHingeInteraction on foldable devices (iOS 27.1+).
    Class hingeCls = NSClassFromString(@"UIHingeInteraction");
    SEL initSel = sel_registerName("initWithUpdateHandler:");
    if (hingeCls && [hingeCls instancesRespondToSelector:initSel]) {
        void (^handler)(id, id) = ^(id interaction, id update) {
            (void)interaction;
            id hinge = nil;
            SEL hingeSel = sel_registerName("hinge");
            if (update && [update respondsToSelector:hingeSel]) {
                hinge = ((id (*)(id, SEL))objc_msgSend)(update, hingeSel);
            }
            if (hinge) {
                NSInteger st = 0;
                CGFloat angle = 0.0;
                SEL stSel = sel_registerName("status");
                SEL angSel = sel_registerName("angle");
                if ([hinge respondsToSelector:stSel]) {
                    st = ((NSInteger (*)(id, SEL))objc_msgSend)(hinge, stSel);
                }
                if ([hinge respondsToSelector:angSel]) {
                    angle = ((CGFloat (*)(id, SEL))objc_msgSend)(hinge, angSel);
                }
                atomic_store_explicit(&g_hinge_status, (int)st, memory_order_release);
                store_angle((double)angle);
            } else {
                atomic_store_explicit(&g_hinge_status, -1, memory_order_release);
                store_angle(0.0);
            }
            if (on_change) {
                on_change();
            }
        };
        id alloced = ((id (*)(Class, SEL))objc_msgSend)(hingeCls, sel_registerName("alloc"));
        id interaction = ((id (*)(id, SEL, id))objc_msgSend)(alloced, initSel, handler);
        if (interaction) {
            [view addInteraction:(id<UIInteraction>)interaction];
        }
    }

    // 2. Register for system trait changes affecting verticalBarEdge (iOS 27.1+).
    SEL traitsSel = sel_registerName("systemTraitsAffectingVerticalBarEdge");
    SEL regSel = sel_registerName("registerForTraitChanges:withHandler:");
    if ([UITraitCollection respondsToSelector:traitsSel] && [view respondsToSelector:regSel]) {
        NSArray *traits = ((id (*)(Class, SEL))objc_msgSend)([UITraitCollection class], traitsSel);
        if (traits && traits.count > 0) {
            void (^traitHandler)(id, id) = ^(id env, id prev) {
                (void)env;
                (void)prev;
                if (on_change) {
                    on_change();
                }
            };
            ((id (*)(id, SEL, id, id))objc_msgSend)(view, regSel, traits, traitHandler);
        }
    }
}

/// Returns: -1 = unavailable/non-foldable, 0 = Unknown, 1 = Closed, 2 = PartiallyOpen, 3 = FullyOpen.
int hp_hinge_state(double *out_angle) {
    if (out_angle) {
        *out_angle = load_angle();
    }
    return atomic_load_explicit(&g_hinge_status, memory_order_acquire);
}

/// Returns `UITraitCollection.verticalBarEdge`: 0 = Unspecified, 1 = Leading, 2 = Trailing.
int hp_vertical_bar_edge(void *view_ptr) {
    if (!view_ptr) return 0;
    UIView *view = (__bridge UIView *)view_ptr;
    UITraitCollection *tc = view.traitCollection;
    SEL edgeSel = sel_registerName("verticalBarEdge");
    if (tc && [tc respondsToSelector:edgeSel]) {
        NSInteger edge = ((NSInteger (*)(id, SEL))objc_msgSend)(tc, edgeSel);
        if (edge == 1 || edge == 2) {
            return (int)edge;
        }
    }
    return 0;
}

/// Calls `[vc setNeedsUpdateOfVerticalBarConfiguration]` when available (iOS 27.1+).
void hp_vc_update_vertical_bar(void *vc_ptr) {
    if (!vc_ptr) return;
    UIViewController *vc = (__bridge UIViewController *)vc_ptr;
    SEL sel = sel_registerName("setNeedsUpdateOfVerticalBarConfiguration");
    if ([vc respondsToSelector:sel]) {
        ((void (*)(id, SEL))objc_msgSend)(vc, sel);
    }
}
