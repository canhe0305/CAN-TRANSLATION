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
