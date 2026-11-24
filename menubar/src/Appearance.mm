// Menu bar appearance: tint / shadow / border / shape drawn into one click-through transparent
// window per screen. Public APIs only (NSPanel, CALayer, CGWindowList).
#import <Cocoa/Cocoa.h>
#import <QuartzCore/QuartzCore.h>
#include <cmath>
#import "Appearance.h"
#import "Items.h"
#import "Sections.h"
#import "Settings.h"

namespace {
// Room below the bar for the soft shadow.
const CGFloat kShadowExtent = 12;
const CFTimeInterval kAnimation = 0.15;
// Gap between the two pills of the split shape.
const CGFloat kSplitGap = 6;
}

#pragma mark - Parsed settings

struct OWAppearanceConfig {
    enum Tint { None, Solid, Gradient } tint = None;
    NSColor *colorObj = nil, *color2Obj = nil, *borderColor = nil;
    BOOL shadow = NO, border = NO, round = YES;
    CGFloat borderWidth = 1;
    enum Shape { ShapeNone, Full, Split } shape = ShapeNone;
    CGFloat leading = 0, trailing = 0;

    BOOL active() const { return tint != None || shadow || border; }
};

static NSColor *OWParseColor(id v, NSColor *fallback) {
    if (![v isKindOfClass:NSString.class]) return fallback;
    NSString *s = [(NSString *)v stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
    if ([s hasPrefix:@"#"]) s = [s substringFromIndex:1];
    if (s.length != 6 && s.length != 8) return fallback;
    unsigned long long x = 0;
    if (![[NSScanner scannerWithString:s] scanHexLongLong:&x]) return fallback;
    CGFloat a = 1;
    if (s.length == 8) { a = (x & 0xFF) / 255.0; x >>= 8; }
    return [NSColor colorWithSRGBRed:((x >> 16) & 0xFF) / 255.0 green:((x >> 8) & 0xFF) / 255.0
                                blue:(x & 0xFF) / 255.0 alpha:a];
}

static OWAppearanceConfig OWReadConfig(void) {
    OWAppearanceConfig c;
    NSDictionary *a = OWSettingsCurrent()[@"appearance"];
    if (![a isKindOfClass:NSDictionary.class]) return c;
    NSDictionary *tint = a[@"tint"], *border = a[@"border"], *shape = a[@"shape"];
    NSString *mode = [tint isKindOfClass:NSDictionary.class] ? tint[@"mode"] : nil;
    if ([mode isEqual:@"solid"]) c.tint = OWAppearanceConfig::Solid;
    else if ([mode isEqual:@"gradient"]) c.tint = OWAppearanceConfig::Gradient;
    if (c.tint != OWAppearanceConfig::None) {
        c.colorObj = OWParseColor(tint[@"color"], NSColor.clearColor);
        c.color2Obj = c.tint == OWAppearanceConfig::Gradient ? OWParseColor(tint[@"color2"], c.colorObj) : c.colorObj;
    }
    c.shadow = [a[@"shadow"] boolValue];
    if ([border isKindOfClass:NSDictionary.class] && [border[@"enabled"] boolValue]) {
        c.border = YES;
        c.borderColor = OWParseColor(border[@"color"], NSColor.whiteColor);
        c.borderWidth = MAX(0.5, [border[@"width"] doubleValue] ?: 1.0);
    }
    if ([shape isKindOfClass:NSDictionary.class]) {
        NSString *m = shape[@"mode"];
        if ([m isEqual:@"full"]) c.shape = OWAppearanceConfig::Full;
        else if ([m isEqual:@"split"]) c.shape = OWAppearanceConfig::Split;
        c.round = ![shape[@"end_caps"] isEqual:@"square"];
        c.leading = MAX(0, [shape[@"leading_margin"] doubleValue]);
        c.trailing = MAX(0, [shape[@"trailing_margin"] doubleValue]);
    }
    return c;
}

#pragma mark - Window

// Borderless windows at menu bar level are normally pushed below the menu bar by AppKit; keep
// the frame exactly where we put it.
@interface OWOverlayPanel : NSPanel
@end
@implementation OWOverlayPanel
- (NSRect)constrainFrameRect:(NSRect)frameRect toScreen:(NSScreen *)screen { return frameRect; }
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@interface OWOverlay : NSObject
@property (nonatomic, strong) OWOverlayPanel *panel;
@property (nonatomic, strong) CALayer *shadowHost;
@property (nonatomic, strong) CAShapeLayer *shadowShape, *shadowMask, *tintMask, *border;
@property (nonatomic, strong) CAGradientLayer *tint;
@property (nonatomic) CGFloat splitX;     // NAN when unknown
@property (nonatomic) CGFloat barHeight;
@end
@implementation OWOverlay
@end

static NSMutableDictionary<NSNumber *, OWOverlay *> *gOverlays;
static NSTimer *gTimer;
static BOOL gInstalled;
static NSUInteger gGeneration;   // invalidates pending fade-out completions

static CGDirectDisplayID OWDisplayID(NSScreen *s) {
    return (CGDirectDisplayID)[s.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
}

// Height of the menu bar band of a screen. The notch screens' safe-area inset is the bar height;
// elsewhere visibleFrame reserves it while the bar is shown. (visibleFrame alone cannot tell whether
// the bar is currently shown: notched screens keep reserving it when auto-hidden.)
static CGFloat OWBarHeight(NSScreen *s) {
    CGFloat h = MAX(NSMaxY(s.frame) - NSMaxY(s.visibleFrame), s.safeAreaInsets.top);
    return h > 0 ? h : NSStatusBar.systemStatusBar.thickness;
}

// Displays whose system menu bar window is currently on screen at the top edge, with the bar
// height. Auto-hide and full screen take the window off screen; during the slide-in animation it
// is not yet at y=0, so the overlay appears once the bar has settled.
// OPENWINDOW_MENUBAR_APPEARANCE_FORCE=1 (tests) pretends the bar is always shown.
static NSDictionary<NSNumber *, NSNumber *> *OWMenuBarHeights(void) {
    NSMutableDictionary *out = [NSMutableDictionary dictionary];
    BOOL force = getenv("OPENWINDOW_MENUBAR_APPEARANCE_FORCE") != NULL;
    NSArray *info = force ? @[] : CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    for (NSScreen *s in NSScreen.screens) {
        CGDirectDisplayID d = OWDisplayID(s);
        CGFloat h = OWBarHeight(s);
        BOOL shown = force;
        CGRect db = CGDisplayBounds(d);
        for (NSDictionary *w in info) {
            if ([w[(id)kCGWindowLayer] integerValue] != kCGMainMenuWindowLevel) continue;
            if ([w[(id)kCGWindowOwnerPID] intValue] == getpid()) continue;   // our own overlay
            CGRect r;
            if (!CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)w[(id)kCGWindowBounds], &r)) continue;
            if (r.size.width >= db.size.width - 1 && fabs(r.origin.x - db.origin.x) < 1 &&
                fabs(r.origin.y - db.origin.y) < 1 && r.size.height >= h - 1) { shown = YES; break; }
        }
        if (shown) out[@(d)] = @(h);
    }
    return out;
}

static OWOverlay *OWMakeOverlay(void) {
    OWOverlay *o = [OWOverlay new];
    OWOverlayPanel *p = [[OWOverlayPanel alloc] initWithContentRect:NSMakeRect(0, 0, 100, 40)
                                                          styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                                                            backing:NSBackingStoreBuffered defer:NO];
    p.opaque = NO;
    p.backgroundColor = NSColor.clearColor;
    p.hasShadow = NO;
    p.ignoresMouseEvents = YES;
    p.releasedWhenClosed = NO;
    p.hidesOnDeactivate = NO;
    p.floatingPanel = NO;
    p.level = NSStatusWindowLevel;   // see OWOrderOverlay
    p.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary |
                           NSWindowCollectionBehaviorIgnoresCycle | NSWindowCollectionBehaviorFullScreenAuxiliary;
    NSView *v = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 100, 40)];
    v.wantsLayer = YES;
    v.layer.masksToBounds = NO;
    p.contentView = v;

    o.shadowHost = [CALayer layer];
    o.shadowShape = [CAShapeLayer layer];
    o.shadowShape.fillColor = NSColor.blackColor.CGColor;
    o.shadowShape.shadowColor = NSColor.blackColor.CGColor;
    o.shadowShape.shadowOpacity = 0.4;
    o.shadowShape.shadowRadius = 5;
    o.shadowShape.shadowOffset = CGSizeMake(0, -2);
    o.shadowMask = [CAShapeLayer layer];
    o.shadowMask.fillRule = kCAFillRuleEvenOdd;
    o.shadowHost.mask = o.shadowMask;
    [o.shadowHost addSublayer:o.shadowShape];

    o.tint = [CAGradientLayer layer];
    o.tint.startPoint = CGPointMake(0, 0.5);
    o.tint.endPoint = CGPointMake(1, 0.5);
    o.tintMask = [CAShapeLayer layer];
    o.tintMask.fillColor = NSColor.blackColor.CGColor;
    o.tint.mask = o.tintMask;

    o.border = [CAShapeLayer layer];
    o.border.fillColor = nil;

    for (CALayer *l in @[o.shadowHost, o.tint, o.border]) [v.layer addSublayer:l];
    o.splitX = NAN;
    o.panel = p;
    return o;
}

static NSArray<NSValue *> *OWPillRects(const OWAppearanceConfig &c, OWOverlay *o, CGFloat width, CGRect bar) {
    CGFloat l = MIN(c.leading, width / 2), t = MIN(c.trailing, width / 2);
    if (c.shape == OWAppearanceConfig::ShapeNone) return @[[NSValue valueWithRect:bar]];
    CGRect full = CGRectMake(l, bar.origin.y, width - l - t, bar.size.height);
    if (c.shape == OWAppearanceConfig::Full || isnan(o.splitX)) return @[[NSValue valueWithRect:full]];
    CGFloat x = MAX(full.origin.x + 20, MIN(o.splitX - kSplitGap / 2, CGRectGetMaxX(full) - 20));
    CGRect left = CGRectMake(full.origin.x, full.origin.y, x - full.origin.x - kSplitGap / 2, full.size.height);
    CGRect right = CGRectMake(x + kSplitGap / 2, full.origin.y, CGRectGetMaxX(full) - x - kSplitGap / 2, full.size.height);
    return @[[NSValue valueWithRect:left], [NSValue valueWithRect:right]];
}

static CGPathRef OWPillsPath(NSArray<NSValue *> *rects, BOOL round, CGFloat inset) CF_RETURNS_RETAINED;
static CGPathRef OWPillsPath(NSArray<NSValue *> *rects, BOOL round, CGFloat inset) {
    CGMutablePathRef path = CGPathCreateMutable();
    for (NSValue *v in rects) {
        CGRect r = CGRectInset(v.rectValue, inset, inset);
        CGFloat radius = round ? MIN(r.size.height, r.size.width) / 2 : 0;
        CGPathAddRoundedRect(path, NULL, r, radius, radius);
    }
    return path;
}

// Layout and content of one overlay. `bar` is the menu bar band inside the window (view coordinates,
// origin bottom-left; the shadow room is below it).
static void OWLayoutOverlay(OWOverlay *o, const OWAppearanceConfig &c, CGFloat width, CGFloat barH) {
    CGRect bounds = CGRectMake(0, 0, width, barH + kShadowExtent);
    CGRect bar = CGRectMake(0, kShadowExtent, width, barH);
    NSArray<NSValue *> *pills = OWPillRects(c, o, width, bar);
    BOOL square = c.shape == OWAppearanceConfig::ShapeNone;
    BOOL round = c.round && !square;

    for (CALayer *l in @[o.shadowHost, o.shadowShape, o.shadowMask, o.tint, o.tintMask, o.border]) l.frame = bounds;

    CGPathRef shape = OWPillsPath(pills, round, 0);
    o.tint.hidden = c.tint == OWAppearanceConfig::None;
    if (!o.tint.hidden) {
        o.tint.colors = @[(__bridge id)c.colorObj.CGColor, (__bridge id)c.color2Obj.CGColor];
        o.tintMask.path = shape;
    }

    o.shadowHost.hidden = !c.shadow;
    if (c.shadow) {
        o.shadowShape.path = shape;
        CGMutablePathRef hole = CGPathCreateMutable();
        CGPathAddRect(hole, NULL, bounds);
        CGPathAddPath(hole, NULL, shape);
        o.shadowMask.path = hole;
        CGPathRelease(hole);
    }

    o.border.hidden = !c.border;
    if (c.border) {
        o.border.strokeColor = c.borderColor.CGColor;
        o.border.lineWidth = c.borderWidth;
        if (square) {
            // Hairline on the bottom edge, inset so the stroke stays inside the bar.
            CGMutablePathRef line = CGPathCreateMutable();
            CGFloat y = bar.origin.y + c.borderWidth / 2;
            CGPathMoveToPoint(line, NULL, 0, y);
            CGPathAddLineToPoint(line, NULL, width, y);
            o.border.path = line;
            CGPathRelease(line);
        } else {
            CGPathRef ring = OWPillsPath(pills, round, c.borderWidth / 2);
            o.border.path = ring;
            CGPathRelease(ring);
        }
    }
    CGPathRelease(shape);
}

// Leading x (view coordinates) of the status items on this screen, NAN when none are visible.
static CGFloat OWSplitX(NSScreen *s) {
    CGRect db = CGDisplayBounds(OWDisplayID(s));
    CGFloat minX = INFINITY;
    for (OWMenuBarItem *it in OWListMenuBarItems(YES)) {
        if (it.hiddenOffscreen || it.display != OWDisplayID(s)) continue;
        CGFloat x = it.frame.origin.x - db.origin.x;
        if (x < 0 || CGRectGetMaxX(it.frame) > CGRectGetMaxX(db) + 1) continue;
        minX = MIN(minX, x);
    }
    return std::isinf(minX) ? NAN : minX;
}

// The overlay is a level-25 window (kCGStatusWindowLevel). Findings on macOS 26: the system menu
// bar window (level 24) paints an opaque wallpaper backdrop, so an overlay at or below 24 is
// invisible; and ordering relative to windows of other processes (orderWindow:relativeTo:,
// orderBack:, even SkyLight's SLSOrderWindow) has no effect, so the overlay cannot be slipped
// under third-party status items. It therefore sits in front of the menu bar contents, and the
// tint is applied with the user's alpha over titles and icons.
static void OWOrderOverlay(OWOverlay *o) {
    [o.panel orderFrontRegardless];
}

static void OWDebugLog(NSString *what) {
    if (!getenv("OPENWINDOW_MENUBAR_DEBUG_APPEARANCE")) return;
    NSArray *info = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    for (NSNumber *d in gOverlays) {
        OWOverlay *o = gOverlays[d];
        CGWindowID wid = (CGWindowID)o.panel.windowNumber;
        NSInteger order = -1, i = 0, topStatus = -1, menuBar = -1;
        for (NSDictionary *w in info) {
            NSInteger layer = [w[(id)kCGWindowLayer] integerValue];
            if ([w[(id)kCGWindowNumber] unsignedIntValue] == wid) order = i;
            if (layer == kCGStatusWindowLevel && topStatus < 0) topStatus = i;
            if (layer == kCGMainMenuWindowLevel && [w[(id)kCGWindowOwnerName] isEqual:@"Window Server"] && menuBar < 0) menuBar = i;
            i++;
        }
        NSRect f = o.panel.frame;
        fprintf(stderr, "[appearance] %s display=%u window=%u frame=(%.0f,%.0f %.0fx%.0f) level=%ld alpha=%.2f "
                "zOrder=%ld topStatusItemZ=%ld menuBarZ=%ld (lower = nearer front)\n",
                what.UTF8String, d.unsignedIntValue, wid, f.origin.x, f.origin.y, f.size.width, f.size.height,
                (long)o.panel.level, o.panel.alphaValue, (long)order, (long)topStatus, (long)menuBar);
    }
}

static void OWRemoveOverlay(NSNumber *key, OWOverlay *o) {
    NSUInteger gen = gGeneration;
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = kAnimation;
        o.panel.animator.alphaValue = 0;
    } completionHandler:^{
        if (gen != gGeneration) return;   // reconfigured meanwhile
        [o.panel orderOut:nil];
        [o.panel close];
    }];
}

static void OWStopTimer(void) { [gTimer invalidate]; gTimer = nil; }

static void OWRefresh(void);
static NSString *gSignature;
static void OWStartTimer(void) {
    if (gTimer) return;
    // No notification exists for menu bar auto-hide or for third-party items appearing, so
    // poll (cheap: unchanged state is skipped via the signature).
    gTimer = [NSTimer scheduledTimerWithTimeInterval:0.3 repeats:YES block:^(NSTimer *) { OWRefresh(); }];
    gTimer.tolerance = 0.1;
}

static void OWRefresh(void) {
    OWAppearanceConfig c = OWReadConfig();
    NSDictionary<NSNumber *, NSNumber *> *heights = c.active() ? OWMenuBarHeights() : @{};
    if (!gOverlays) gOverlays = [NSMutableDictionary new];

    // Skip when nothing relevant changed, so polling does not re-order or re-animate windows.
    NSMutableDictionary<NSNumber *, NSNumber *> *splits = [NSMutableDictionary dictionary];
    if (c.active() && c.shape == OWAppearanceConfig::Split) {
        for (NSScreen *s in NSScreen.screens) if (heights[@(OWDisplayID(s))]) splits[@(OWDisplayID(s))] = @(OWSplitX(s));
    }
    NSString *sig = [NSString stringWithFormat:@"%@|%@|%@|%@", OWSettingsCurrent()[@"appearance"], heights, splits,
                     [NSScreen.screens valueForKey:@"frame"]];
    if ([sig isEqualToString:gSignature]) return;
    gSignature = sig;

    NSMutableSet<NSNumber *> *wanted = [NSMutableSet set];
    if (c.active()) {
        for (NSScreen *s in NSScreen.screens) if (heights[@(OWDisplayID(s))]) [wanted addObject:@(OWDisplayID(s))];
    }
    gGeneration++;
    for (NSNumber *k in gOverlays.allKeys) {
        if ([wanted containsObject:k]) continue;
        OWRemoveOverlay(k, gOverlays[k]);
        [gOverlays removeObjectForKey:k];
    }
    if (!c.active()) { OWStopTimer(); OWDebugLog(@"removed"); return; }
    OWStartTimer();

    for (NSScreen *s in NSScreen.screens) {
        NSNumber *key = @(OWDisplayID(s));
        if (![wanted containsObject:key]) continue;
        CGFloat barH = heights[key].doubleValue;
        OWOverlay *o = gOverlays[key];
        BOOL fresh = !o;
        if (fresh) { o = OWMakeOverlay(); o.panel.alphaValue = 0; gOverlays[key] = o; }
        o.splitX = splits[key] ? splits[key].doubleValue : NAN;
        o.barHeight = barH;

        NSRect f = NSMakeRect(s.frame.origin.x, NSMaxY(s.frame) - barH - kShadowExtent, s.frame.size.width, barH + kShadowExtent);
        if (!NSEqualRects(o.panel.frame, f)) [o.panel setFrame:f display:NO];
        [CATransaction begin];
        [CATransaction setAnimationDuration:fresh ? 0 : kAnimation];
        OWLayoutOverlay(o, c, f.size.width, barH);
        [CATransaction commit];
        OWOrderOverlay(o);
        if (o.panel.alphaValue < 1) {
            [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
                ctx.duration = kAnimation;
                o.panel.animator.alphaValue = 1;
            }];
        }
    }
    OWDebugLog(@"applied");
}

void OWAppearanceInstall(void) {
    if (gInstalled) return;
    gInstalled = YES;
    NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
    NSOperationQueue *main = NSOperationQueue.mainQueue;
    void (^refresh)(NSNotification *) = ^(NSNotification *) { OWRefresh(); };
    [nc addObserverForName:OWSettingsChangedNotification object:nil queue:main usingBlock:refresh];
    [nc addObserverForName:NSApplicationDidChangeScreenParametersNotification object:nil queue:main usingBlock:refresh];
    [nc addObserverForName:OWSectionsChangedNotification object:nil queue:main usingBlock:^(NSNotification *) {
        // Items finish moving a moment after the section flips.
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.4 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ OWRefresh(); });
    }];
    [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceActiveSpaceDidChangeNotification
                                                                object:nil queue:main usingBlock:refresh];
    OWRefresh();
}
