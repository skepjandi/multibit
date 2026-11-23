// macOS: desktop-level, click-through, all-spaces window.
#include "Placement.h"

#import <AppKit/AppKit.h>

#include <QGuiApplication>
#include <QQuickView>
#include <QScreen>

namespace placement {

bool prepareSession(QString *) {
    // No Dock icon, no menu bar.
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    return true;
}

void prepareWindow(QQuickView *view, QScreen *screen) {
    view->setScreen(screen);
    view->setFlags(Qt::FramelessWindowHint | Qt::WindowDoesNotAcceptFocus
                   | Qt::WindowTransparentForInput);
}

static NSWindow *nsWindowOf(QQuickView *view) {
    NSView *nsView = (__bridge NSView *)reinterpret_cast<void *>(view->winId());
    return nsView ? [nsView window] : nil;
}

bool attach(QQuickView *view, QScreen *, QString *error) {
    NSWindow *w = nsWindowOf(view);
    if (!w) {
        if (error) *error = QStringLiteral("no NSWindow behind the Qt window");
        return false;
    }
    // One above the system wallpaper window, still below the desktop icons.
    [w setLevel:CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1];
    [w setCollectionBehavior:NSWindowCollectionBehaviorCanJoinAllSpaces
                             | NSWindowCollectionBehaviorStationary
                             | NSWindowCollectionBehaviorIgnoresCycle
                             | NSWindowCollectionBehaviorFullScreenNone];
    [w setIgnoresMouseEvents:YES];
    [w setHasShadow:NO];
    [w setOpaque:YES];
    [w setReleasedWhenClosed:NO];
    [w setCanHide:NO];
    return true;
}

void settle(QQuickView *view, QScreen *screen) {
    NSWindow *w = nsWindowOf(view);
    if (!w) return;
    const QRect g = screen->geometry();
    // Qt geometry is top-left based; AppKit is bottom-left of the primary screen.
    NSScreen *primary = [[NSScreen screens] firstObject];
    const CGFloat top = primary ? NSMaxY([primary frame]) : g.bottom() + 1;
    NSRect frame = NSMakeRect(g.x(), top - g.y() - g.height(), g.width(), g.height());
    [w setFrame:frame display:YES];
    [w orderBack:nil];
}

}  // namespace placement
