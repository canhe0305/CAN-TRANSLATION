#import <AppKit/AppKit.h>
#import <Foundation/Foundation.h>
#include <stdbool.h>
#include <stdint.h>

typedef void (*CanFullscreenCallback)(bool is_fullscreen, void *ctx);

@interface CanFullscreenObserver : NSObject
@property(nonatomic, assign) CanFullscreenCallback callback;
@property(nonatomic, assign) void *ctx;
@end

@implementation CanFullscreenObserver

- (void)onWillEnterFullScreen:(NSNotification *)notification {
    (void)notification;
    if (self.callback) {
        self.callback(true, self.ctx);
    }
}

- (void)onDidEnterFullScreen:(NSNotification *)notification {
    (void)notification;
    if (self.callback) {
        self.callback(true, self.ctx);
    }
}

- (void)onWillExitFullScreen:(NSNotification *)notification {
    (void)notification;
    if (self.callback) {
        self.callback(false, self.ctx);
    }
}

- (void)onDidExitFullScreen:(NSNotification *)notification {
    (void)notification;
    if (self.callback) {
        self.callback(false, self.ctx);
    }
}

@end

// Keep strong reference for the lifetime of the main window.
static CanFullscreenObserver *g_main_fullscreen_observer = nil;

void can_macos_configure_fullscreen(void *ns_window_ptr, CanFullscreenCallback callback, void *ctx) {
    if (!ns_window_ptr) {
        return;
    }
    NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
    dispatch_async(dispatch_get_main_queue(), ^{
        win.collectionBehavior |= NSWindowCollectionBehaviorFullScreenPrimary;
        NSButton *zoomBtn = [win standardWindowButton:NSWindowZoomButton];
        if (zoomBtn) {
            zoomBtn.enabled = YES;
        }

        if (g_main_fullscreen_observer) {
            [[NSNotificationCenter defaultCenter] removeObserver:g_main_fullscreen_observer];
            g_main_fullscreen_observer = nil;
        }

        CanFullscreenObserver *obs = [[CanFullscreenObserver alloc] init];
        obs.callback = callback;
        obs.ctx = ctx;
        g_main_fullscreen_observer = obs;

        NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
        [nc addObserver:obs
               selector:@selector(onWillEnterFullScreen:)
                   name:NSWindowWillEnterFullScreenNotification
                 object:win];
        [nc addObserver:obs
               selector:@selector(onDidEnterFullScreen:)
                   name:NSWindowDidEnterFullScreenNotification
                 object:win];
        [nc addObserver:obs
               selector:@selector(onWillExitFullScreen:)
                   name:NSWindowWillExitFullScreenNotification
                 object:win];
        [nc addObserver:obs
               selector:@selector(onDidExitFullScreen:)
                   name:NSWindowDidExitFullScreenNotification
                 object:win];
    });
}

void can_macos_configure_snip_window(void *ns_window_ptr, uint32_t display_id) {
    if (!ns_window_ptr) {
        return;
    }
    NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSScreen *targetScreen = nil;
        if (display_id != 0) {
            for (NSScreen *s in [NSScreen screens]) {
                NSNumber *num = s.deviceDescription[@"NSScreenNumber"];
                if (num && num.unsignedIntValue == display_id) {
                    targetScreen = s;
                    break;
                }
            }
        }
        if (!targetScreen) {
            targetScreen = [NSScreen mainScreen] ?: [NSScreen screens].firstObject;
        }
        // NSStatusWindowLevel + 1 (26): covers menu bar (24) & Dock (20),
        // without blocking macOS system permission dialogs or Force Quit.
        win.level = NSStatusWindowLevel + 1;
        win.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                                 NSWindowCollectionBehaviorFullScreenAuxiliary |
                                 NSWindowCollectionBehaviorTransient;
        win.hasShadow = NO;
        win.hidesOnDeactivate = NO;
        if (targetScreen) {
            [win setFrame:targetScreen.frame display:YES];
        }
        [NSApp activateIgnoringOtherApps:YES];
        [win makeKeyAndOrderFront:nil];
    });
}
