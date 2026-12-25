// Native macOS AppKit / Foundation / Network helpers so Holo Manga runs cleanly
// inside the Mac App Store App Sandbox without spawning shell tools (`defaults`,
// `scutil`, `open`) or touching CoreWLAN.
#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#import <Network/Network.h>
#include <dispatch/dispatch.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>

// 1. Reduce Motion (replaces `defaults read com.apple.universalaccess reduceMotion`).
int hm_mac_reduce_motion(void) {
    @autoreleasepool {
        return [[NSWorkspace sharedWorkspace] accessibilityDisplayShouldReduceMotion] ? 1 : 0;
    }
}

// 2. Open URL or local file path (replaces `/usr/bin/open`).
int hm_mac_open_url(const char *raw) {
    if (!raw || !raw[0]) return 0;
    @autoreleasepool {
        NSString *s = [NSString stringWithUTF8String:raw];
        if (!s) return 0;
        NSURL *u = nil;
        if ([s hasPrefix:@"/"]) {
            u = [NSURL fileURLWithPath:s];
        } else {
            u = [NSURL URLWithString:s];
        }
        if (!u) return 0;
        __block BOOL ok = NO;
        if ([NSThread isMainThread]) {
            ok = [[NSWorkspace sharedWorkspace] openURL:u];
        } else {
            dispatch_sync(dispatch_get_main_queue(), ^{
                ok = [[NSWorkspace sharedWorkspace] openURL:u];
            });
        }
        return ok ? 1 : 0;
    }
}

// 3. Computer display name (replaces `scutil --get ComputerName`).
// Uses POSIX gethostname() directly — instant kernel sysctl, zero mDNS/network lookups
// (unlike NSProcessInfo.hostName which blocks inside App Sandbox waiting on mDNSResponder).
int hm_mac_computer_name(char *buf, size_t cap) {
    if (!buf || cap < 2) return 0;
    buf[0] = '\0';
    if (gethostname(buf, cap - 1) != 0) return 0;
    buf[cap - 1] = '\0';
    size_t len = strlen(buf);
    if (len > 6 && strcmp(buf + len - 6, ".local") == 0) {
        buf[len - 6] = '\0';
    }
    return buf[0] != '\0' ? 1 : 0;
}

// 4. Sandbox-safe Wi-Fi reachability via Network.framework (replaces CoreWLAN).
// Returns: 1 = Wi-Fi satisfied, 0 = Wi-Fi not satisfied, -1 = not yet known.
static _Atomic int g_wifi_state = -1;
static nw_path_monitor_t g_wifi_mon = nil;

static void ensure_wifi_monitor(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        nw_path_monitor_t mon = nw_path_monitor_create_with_type(nw_interface_type_wifi);
        if (!mon) return;
        dispatch_queue_t q = dispatch_queue_create("app.holocollab.manga.wifi", DISPATCH_QUEUE_SERIAL);
        nw_path_monitor_set_update_handler(mon, ^(nw_path_t path) {
            nw_path_status_t st = nw_path_get_status(path);
            atomic_store(&g_wifi_state, st == nw_path_status_satisfied ? 1 : 0);
        });
        nw_path_monitor_set_queue(mon, q);
        nw_path_monitor_start(mon);
        g_wifi_mon = mon;
    });
}

int hm_mac_wifi_online(void) {
    ensure_wifi_monitor();
    return atomic_load(&g_wifi_state);
}

// 5. Security-Scoped Bookmarks for user-picked folders (Local Library & Auto-Backup).
static NSMutableArray<NSURL *> *g_scoped_urls = nil;

ssize_t hm_mac_create_bookmark(const char *path, uint8_t *out, size_t cap) {
    if (!path || !path[0] || !out || cap == 0) return -1;
    @autoreleasepool {
        NSString *p = [NSString stringWithUTF8String:path];
        if (!p) return -1;
        NSURL *u = [NSURL fileURLWithPath:p isDirectory:YES];
        if (!u) return -1;
        NSError *err = nil;
        NSData *data = [u bookmarkDataWithOptions:NSURLBookmarkCreationWithSecurityScope
                   includingResourceValuesForKeys:nil
                                    relativeToURL:nil
                                            error:&err];
        if (!data) {
            // Outside an App Sandbox (e.g. direct DMG), fall back to a standard bookmark.
            err = nil;
            data = [u bookmarkDataWithOptions:0
               includingResourceValuesForKeys:nil
                                relativeToURL:nil
                                        error:&err];
        }
        if (!data || data.length == 0 || data.length > cap) return -1;
        memcpy(out, data.bytes, data.length);
        return (ssize_t)data.length;
    }
}

int hm_mac_start_bookmark(const uint8_t *bytes, size_t len, char *out_path, size_t path_cap) {
    if (!bytes || len == 0) return 0;
    @autoreleasepool {
        NSData *data = [NSData dataWithBytes:bytes length:len];
        BOOL stale = NO;
        NSError *err = nil;
        NSURL *u = [NSURL URLByResolvingBookmarkData:data
                                             options:NSURLBookmarkResolutionWithSecurityScope
                                       relativeToURL:nil
                                 bookmarkDataIsStale:&stale
                                               error:&err];
        if (!u) {
            err = nil;
            u = [NSURL URLByResolvingBookmarkData:data
                                          options:0
                                    relativeToURL:nil
                              bookmarkDataIsStale:&stale
                                            error:&err];
        }
        if (!u) return 0;
        [u startAccessingSecurityScopedResource];
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            g_scoped_urls = [NSMutableArray array];
        });
        @synchronized (g_scoped_urls) {
            [g_scoped_urls addObject:u];
        }
        if (out_path && path_cap > 0 && u.path.UTF8String) {
            strlcpy(out_path, u.path.UTF8String, path_cap);
        }
        return 1;
    }
}

// 6. Standard macOS menu bar (App / Edit / Window) so Cmd+Q, Cmd+H, Cmd+M, Cmd+W,
// Cut/Copy/Paste, and About work as macOS HIG & Mac App Store Review expect.
void hm_mac_setup_menu(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_block_t build = ^{
            @autoreleasepool {
                NSApplication *app = [NSApplication sharedApplication];
                if (!app) return;
                NSMenu *bar = [[NSMenu alloc] init];

                // Application menu
                NSMenuItem *appItem = [[NSMenuItem alloc] init];
                NSMenu *appMenu = [[NSMenu alloc] initWithTitle:@"Holo Manga"];
                [appMenu addItemWithTitle:@"About Holo Manga"
                                   action:@selector(orderFrontStandardAboutPanel:)
                            keyEquivalent:@""];
                [appMenu addItem:[NSMenuItem separatorItem]];
                [appMenu addItemWithTitle:@"Hide Holo Manga"
                                   action:@selector(hide:)
                            keyEquivalent:@"h"];
                NSMenuItem *hideOthers = [appMenu addItemWithTitle:@"Hide Others"
                                                            action:@selector(hideOtherApplications:)
                                                     keyEquivalent:@"h"];
                hideOthers.keyEquivalentModifierMask = NSEventModifierFlagOption | NSEventModifierFlagCommand;
                [appMenu addItemWithTitle:@"Show All"
                                   action:@selector(unhideAllApplications:)
                            keyEquivalent:@""];
                [appMenu addItem:[NSMenuItem separatorItem]];
                [appMenu addItemWithTitle:@"Quit Holo Manga"
                                   action:@selector(terminate:)
                            keyEquivalent:@"q"];
                appItem.submenu = appMenu;
                [bar addItem:appItem];

                // Edit menu (standard shortcuts for text prompts / search)
                NSMenuItem *editItem = [[NSMenuItem alloc] init];
                NSMenu *editMenu = [[NSMenu alloc] initWithTitle:@"Edit"];
                [editMenu addItemWithTitle:@"Cut" action:@selector(cut:) keyEquivalent:@"x"];
                [editMenu addItemWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@"c"];
                [editMenu addItemWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
                [editMenu addItemWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
                editItem.submenu = editMenu;
                [bar addItem:editItem];

                // Window menu
                NSMenuItem *winItem = [[NSMenuItem alloc] init];
                NSMenu *winMenu = [[NSMenu alloc] initWithTitle:@"Window"];
                [winMenu addItemWithTitle:@"Minimize" action:@selector(performMiniaturize:) keyEquivalent:@"m"];
                [winMenu addItemWithTitle:@"Zoom" action:@selector(performZoom:) keyEquivalent:@""];
                [winMenu addItemWithTitle:@"Close" action:@selector(performClose:) keyEquivalent:@"w"];
                [winMenu addItem:[NSMenuItem separatorItem]];
                [winMenu addItemWithTitle:@"Bring All to Front" action:@selector(arrangeInFront:) keyEquivalent:@""];
                winItem.submenu = winMenu;
                [bar addItem:winItem];

                app.mainMenu = bar;
                app.windowsMenu = winMenu;
            }
        };
        if ([NSThread isMainThread]) {
            build();
        } else {
            dispatch_async(dispatch_get_main_queue(), build);
        }
    });
}

// 7. Apple Event kAEGetURL handler for custom URL scheme (`holomanga://add-repo`,
// `holomanga://add-extension`). Completely App Sandbox-safe (zero sockets or private APIs).
typedef void (*hm_mac_url_cb)(const char *url);
static hm_mac_url_cb g_url_cb = NULL;

@interface HoloMacUrlHandler : NSObject
- (void)handleGetURLEvent:(NSAppleEventDescriptor *)event withReplyEvent:(NSAppleEventDescriptor *)replyEvent;
@end

@implementation HoloMacUrlHandler
- (void)handleGetURLEvent:(NSAppleEventDescriptor *)event withReplyEvent:(NSAppleEventDescriptor *)replyEvent {
    (void)replyEvent;
    NSString *url = [[event paramDescriptorForKeyword:keyDirectObject] stringValue];
    if (url && url.UTF8String && g_url_cb) {
        g_url_cb(url.UTF8String);
    }
    [NSApp activateIgnoringOtherApps:YES];
}
@end

static HoloMacUrlHandler *g_url_handler = nil;

void hm_mac_install_url_handler(hm_mac_url_cb cb) {
    static dispatch_once_t once;
    g_url_cb = cb;
    dispatch_once(&once, ^{
        dispatch_block_t install = ^{
            @autoreleasepool {
                g_url_handler = [[HoloMacUrlHandler alloc] init];
                [[NSAppleEventManager sharedAppleEventManager]
                    setEventHandler:g_url_handler
                        andSelector:@selector(handleGetURLEvent:withReplyEvent:)
                      forEventClass:kInternetEventClass
                         andEventID:kAEGetURL];
            }
        };
        if ([NSThread isMainThread]) {
            install();
        } else {
            dispatch_async(dispatch_get_main_queue(), install);
        }
    });
}
