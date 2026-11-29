#import "PanelKit.h"

@implementation OWPanelRowView
- (void)drawSelectionInRect:(NSRect)r {
    NSRect b = NSInsetRect(self.bounds, 6, 1);
    [hex(0x8d8cff, 0.12) setFill];
    [[NSBezierPath bezierPathWithRoundedRect:b xRadius:4 yRadius:4] fill];
    [accent() setFill];
    NSRectFill(NSMakeRect(b.origin.x, b.origin.y + 6, 2, b.size.height - 12));
}
@end

@implementation OWKeyPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)route:(NSEvent *)e handled:(BOOL *)h { if (self.onKey) self.onKey(e, h); }
- (void)sendEvent:(NSEvent *)e {
    BOOL handled = NO;
    if (e.type == NSEventTypeKeyDown) [self route:e handled:&handled];
    if (!handled) [super sendEvent:e];
}
- (BOOL)performKeyEquivalent:(NSEvent *)e {
    BOOL handled = NO;
    if (e.type == NSEventTypeKeyDown) [self route:e handled:&handled];
    return handled ?: [super performKeyEquivalent:e];
}
@end

OWKeyPanel *OWMakeGraphitePanel(CGFloat width, CGFloat height, NSVisualEffectView **surface) {
    OWKeyPanel *panel = [[OWKeyPanel alloc] initWithContentRect:NSMakeRect(0, 0, width, height)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    panel.floatingPanel = YES;                  // before level: it resets the level
    panel.level = NSStatusWindowLevel;
    panel.opaque = NO;
    panel.backgroundColor = NSColor.clearColor;
    panel.hasShadow = YES;
    panel.hidesOnDeactivate = NO;
    panel.releasedWhenClosed = NO;
    panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;

    NSVisualEffectView *fx = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, width, height)];
    fx.material = NSVisualEffectMaterialHUDWindow;
    fx.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    fx.state = NSVisualEffectStateActive;
    fx.wantsLayer = YES;
    fx.layer.cornerRadius = 12;
    fx.layer.masksToBounds = YES;
    fx.layer.backgroundColor = hex(0x14151a, 0.93).CGColor;     // graphite tint over the blur
    fx.layer.borderWidth = 0.5;
    fx.layer.borderColor = hex(0xf2ede4, 0.16).CGColor;
    panel.contentView = fx;
    if (surface) *surface = fx;
    return panel;
}

NSPoint OWPanelOriginOnMouseScreen(NSSize size) {
    NSScreen *screen = NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    NSPoint m = NSEvent.mouseLocation;
    for (NSScreen *s in NSScreen.screens) {
        NSRect f = s.frame;   // inclusive edges: the pointer sits on the top edge in the menu bar
        if (m.x >= NSMinX(f) && m.x <= NSMaxX(f) && m.y >= NSMinY(f) && m.y <= NSMaxY(f)) screen = s;
    }
    NSRect sf = screen.frame;
    CGFloat top = NSMaxY(sf) - sf.size.height * 0.22;
    return NSMakePoint(NSMidX(sf) - size.width / 2, top - size.height);
}
