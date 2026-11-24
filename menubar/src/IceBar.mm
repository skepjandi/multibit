#import <Cocoa/Cocoa.h>
#import "IceBar.h"
#import "Items.h"
#import "Registry.h"
#import "Settings.h"

// The bar: a non-activating panel just under the menu bar that mirrors the items of one section
// (images captured with Screen Recording, placeholder tiles otherwise) and forwards clicks.

static const CGFloat kPad = 8, kGap = 2, kRowGap = 4, kTileH = 24, kBannerH = 20, kScreenMargin = 8;
static const CGFloat kBelowBar = 4, kRadius = 10;

@interface OWBarFlippedView : NSView @end
@implementation OWBarFlippedView
- (BOOL)isFlipped { return YES; }
@end

#pragma mark - Tile

@interface OWBarTile : NSView
@property (nonatomic, strong) OWMenuBarItem *item;
@property (nonatomic, strong, nullable) NSImage *image;      // item image, nil -> placeholder
@property (nonatomic, strong, nullable) NSImage *appIcon;
@property (nonatomic, copy) void (^onClick)(OWBarTile *tile, BOOL right);
@property (nonatomic) BOOL hovered;
@end

@implementation OWBarTile
- (BOOL)acceptsFirstMouse:(NSEvent *)e { return YES; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    for (NSTrackingArea *a in self.trackingAreas) [self removeTrackingArea:a];
    [self addTrackingArea:[[NSTrackingArea alloc] initWithRect:self.bounds
        options:NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect
        owner:self userInfo:nil]];
}
- (void)mouseEntered:(NSEvent *)e { self.hovered = YES; [self setNeedsDisplay:YES]; }
- (void)mouseExited:(NSEvent *)e { self.hovered = NO; [self setNeedsDisplay:YES]; }
- (void)mouseUp:(NSEvent *)e {
    if (!NSPointInRect([self convertPoint:e.locationInWindow fromView:nil], self.bounds)) return;
    BOOL right = (e.modifierFlags & NSEventModifierFlagControl) != 0;
    if (self.onClick) self.onClick(self, right);
}
- (void)rightMouseUp:(NSEvent *)e { if (self.onClick) self.onClick(self, YES); }

- (void)drawRect:(NSRect)dirty {
    NSRect b = self.bounds;
    if (self.hovered) {
        [[NSColor colorWithWhite:1 alpha:0.14] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:b xRadius:5 yRadius:5] fill];
    }
    if (self.image) {
        NSSize s = self.image.size;
        CGFloat k = MIN(1.0, MIN(b.size.width / MAX(s.width, 1), b.size.height / MAX(s.height, 1)));
        NSRect r = NSMakeRect(NSMidX(b) - s.width * k / 2, NSMidY(b) - s.height * k / 2, s.width * k, s.height * k);
        [self.image drawInRect:r fromRect:NSZeroRect operation:NSCompositingOperationSourceOver
                      fraction:1 respectFlipped:NO hints:nil];
        return;
    }
    [[NSColor colorWithWhite:1 alpha:0.06] setFill];
    [[NSBezierPath bezierPathWithRoundedRect:b xRadius:5 yRadius:5] fill];
    CGFloat x = 4;
    if (self.appIcon) {
        [self.appIcon drawInRect:NSMakeRect(x, (b.size.height - 16) / 2, 16, 16) fromRect:NSZeroRect
                       operation:NSCompositingOperationSourceOver fraction:1 respectFlipped:NO hints:nil];
        x += 21;
    }
    NSDictionary *attrs = @{NSFontAttributeName: [NSFont systemFontOfSize:11],
                            NSForegroundColorAttributeName: NSColor.labelColor};
    NSString *name = self.item.owner ?: @"";
    NSRect lr = NSMakeRect(x, (b.size.height - 14) / 2, b.size.width - x - 4, 14);
    [name drawWithRect:lr options:NSStringDrawingTruncatesLastVisibleLine | NSStringDrawingUsesLineFragmentOrigin
            attributes:attrs context:nil];
}
@end

#pragma mark - Panel

@interface OWBarPanel : NSPanel
@property (nonatomic, copy) void (^onEscape)(void);
@end
@implementation OWBarPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)keyDown:(NSEvent *)e {
    if (e.keyCode == 53 && self.onEscape) { self.onEscape(); return; }
    [super keyDown:e];
}
- (void)cancelOperation:(id)sender { if (self.onEscape) self.onEscape(); }
@end

#pragma mark - Controller

@interface OWBarController : NSObject <NSWindowDelegate>
+ (instancetype)shared;
@property (nonatomic, readonly) BOOL visible;
@property (nonatomic, readonly) OWSection section;
- (void)showSection:(OWSection)s;
- (void)hide;
#ifdef OW_TESTING
@property (nonatomic, readonly) OWBarPanel *panel;
@property (nonatomic, readonly) NSArray<OWBarTile *> *tiles;
#endif
@end

@implementation OWBarController {
    OWBarPanel *_panel;
    NSVisualEffectView *_fx;
    NSArray<OWMenuBarItem *> *_items;
    NSArray<OWBarTile *> *_tiles;
    NSString *_signature;
    NSTimer *_poll, *_rehide;
    id _globalMouse;
    NSUInteger _tick;
    BOOL _visible;
    OWSection _section;
}

+ (instancetype)shared {
    static OWBarController *c; static dispatch_once_t once;
    dispatch_once(&once, ^{ c = [OWBarController new]; });
    return c;
}
- (BOOL)visible { return _visible; }
- (OWSection)section { return _section; }
#ifdef OW_TESTING
- (OWBarPanel *)panel { return _panel; }
- (NSArray<OWBarTile *> *)tiles { return _tiles; }
#endif

- (instancetype)init {
    if ((self = [super init])) {
        NSNotificationCenter *nc = NSNotificationCenter.defaultCenter;
        NSNotificationCenter *wc = NSWorkspace.sharedWorkspace.notificationCenter;
        [wc addObserver:self selector:@selector(environmentChanged:)
                   name:NSWorkspaceActiveSpaceDidChangeNotification object:nil];
        [nc addObserver:self selector:@selector(environmentChanged:)
                   name:NSApplicationDidChangeScreenParametersNotification object:nil];
    }
    return self;
}
- (void)environmentChanged:(NSNotification *)n { if (_visible) [self hide]; }

- (void)ensurePanel {
    if (_panel) return;
    _panel = [[OWBarPanel alloc] initWithContentRect:NSMakeRect(0, 0, 100, 40)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    _panel.floatingPanel = YES;                  // before level: it resets the level
    _panel.level = NSStatusWindowLevel;
    _panel.opaque = NO;
    _panel.backgroundColor = NSColor.clearColor;
    _panel.hasShadow = YES;
    _panel.hidesOnDeactivate = NO;
    _panel.releasedWhenClosed = NO;
    _panel.becomesKeyOnlyIfNeeded = NO;
    _panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    _panel.delegate = self;
    __weak OWBarController *weak = self;
    _panel.onEscape = ^{ [weak hide]; };
    _fx = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, 100, 40)];
    _fx.material = NSVisualEffectMaterialMenu;
    _fx.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    _fx.state = NSVisualEffectStateActive;
    _fx.wantsLayer = YES;
    _fx.layer.cornerRadius = kRadius;
    _fx.layer.masksToBounds = YES;
    _fx.layer.borderWidth = 0.5;
    _fx.layer.borderColor = [NSColor colorWithWhite:1 alpha:0.14].CGColor;
    _panel.contentView = _fx;
}

#pragma mark Show / hide

- (void)showSection:(OWSection)s {
    if (s == OWSectionVisible) return;
    [self ensurePanel];
    _section = s;
    _signature = nil;
    _tick = 0;
    [self rebuildForced:YES];
    [_panel orderFrontRegardless];
    [_panel makeKeyWindow];
    if (!_visible) {
        _visible = YES;
        [self startMonitors];
    }
    [self armRehide];
}

- (void)hide {
    if (!_visible) return;
    _visible = NO;
    [self stopMonitors];
    [_panel orderOut:nil];
    _items = nil; _tiles = nil; _signature = nil;
    for (NSView *v in [_fx.subviews copy]) [v removeFromSuperview];
}

- (void)windowDidResignKey:(NSNotification *)n { if (_visible) [self hide]; }

- (void)startMonitors {
    _poll = [NSTimer timerWithTimeInterval:1.0 target:self selector:@selector(pollTick:) userInfo:nil repeats:YES];
    [NSRunLoop.mainRunLoop addTimer:_poll forMode:NSRunLoopCommonModes];
    __weak OWBarController *weak = self;
    _globalMouse = [NSEvent addGlobalMonitorForEventsMatchingMask:
        NSEventMaskLeftMouseDown | NSEventMaskRightMouseDown | NSEventMaskOtherMouseDown
        handler:^(NSEvent *e) {
            OWBarController *s = weak;
            if (s && s->_visible && !NSPointInRect(NSEvent.mouseLocation, s->_panel.frame)) [s hide];
        }];
}
- (void)stopMonitors {
    [_poll invalidate]; _poll = nil;
    [_rehide invalidate]; _rehide = nil;
    if (_globalMouse) { [NSEvent removeMonitor:_globalMouse]; _globalMouse = nil; }
}

- (void)armRehide {
    [_rehide invalidate]; _rehide = nil;
    if (!_visible || !OWSettingBool(@"auto_rehide")) return;
    NSTimeInterval secs = OWSettingNumber(@"rehide_after_secs");
    if (secs <= 0) return;
    _rehide = [NSTimer timerWithTimeInterval:secs target:self selector:@selector(rehideFired:) userInfo:nil repeats:NO];
    [NSRunLoop.mainRunLoop addTimer:_rehide forMode:NSRunLoopCommonModes];
}
- (void)rehideFired:(NSTimer *)t {
    // Stay open while the pointer is over the bar; check again later.
    if (NSPointInRect(NSEvent.mouseLocation, _panel.frame)) { [self armRehide]; return; }
    [self hide];
}

#pragma mark Content

- (NSArray<OWMenuBarItem *> *)currentItems {
    NSMutableArray *out = [NSMutableArray array];
    for (OWMenuBarItem *it in OWListMenuBarItems(NO))
        if (!it.own && it.section == _section) [out addObject:it];
    return out;
}

- (void)pollTick:(NSTimer *)t {
    if (!_visible) return;
    _tick++;
    [self rebuildForced:(_tick % 3 == 0)];
}

- (NSString *)signatureFor:(NSArray<OWMenuBarItem *> *)items {
    NSMutableString *s = [NSMutableString stringWithFormat:@"%d|", OWHasScreenRecording()];
    for (OWMenuBarItem *it in items)
        [s appendFormat:@"%@:%.0f;", it.itemId, it.frame.size.width];
    return s;
}

- (void)rebuildForced:(BOOL)force {
    NSArray<OWMenuBarItem *> *items = [self currentItems];
    NSString *sig = [self signatureFor:items];
    if (!force && [sig isEqualToString:_signature]) return;
    BOOL listChanged = ![sig isEqualToString:_signature];
    _signature = sig;
    _items = items;
    if (listChanged) {
        [self layoutContent];
        [self positionPanel];
    } else {
        [self refreshImages];
    }
}

- (void)refreshImages {
    BOOL sr = OWHasScreenRecording();
    for (OWBarTile *t in _tiles) {
        NSImage *img = sr ? OWCaptureItemImage(t.item) : nil;
        if (img || t.image) { t.image = img; [t setNeedsDisplay:YES]; }
    }
}

- (OWBarTile *)makeTileForItem:(OWMenuBarItem *)it screenRecording:(BOOL)sr {
    OWBarTile *t = [OWBarTile new];
    t.item = it;
    t.image = sr ? OWCaptureItemImage(it) : nil;
    NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:it.pid];
    t.appIcon = app.icon;
    t.toolTip = it.title.length ? [NSString stringWithFormat:@"%@ — %@", it.owner, it.title] : it.owner;
    CGFloat w = MAX(it.frame.size.width, 16);
    if (!t.image) {
        NSSize ts = [it.owner sizeWithAttributes:@{NSFontAttributeName: [NSFont systemFontOfSize:11]}];
        w = MIN(ceil(ts.width) + (t.appIcon ? 29 : 8), 140);
    }
    t.frame = NSMakeRect(0, 0, w, kTileH);
    __weak OWBarController *weak = self;
    t.onClick = ^(OWBarTile *tile, BOOL right) { [weak activateTile:tile right:right]; };
    return t;
}

- (void)layoutContent {
    for (NSView *v in [_fx.subviews copy]) [v removeFromSuperview];
    BOOL sr = OWHasScreenRecording();
    NSScreen *screen = [self targetScreen];
    CGFloat maxW = screen.frame.size.width - 2 * kScreenMargin;
    NSMutableArray<OWBarTile *> *tiles = [NSMutableArray array];
    for (OWMenuBarItem *it in _items) [tiles addObject:[self makeTileForItem:it screenRecording:sr]];
    _tiles = tiles;

    NSString *note = nil;
    if (!sr) note = @"Grant Screen Recording to see item images";
    else if (tiles.count == 0) note = @"No items in this section";
    // Flow tiles into rows.
    CGFloat x = kPad, y = kPad, rowW = 0, widest = 0;
    NSMutableArray *rowViews = [NSMutableArray array];
    if (note) { y += kBannerH + 2; }
    for (OWBarTile *t in tiles) {
        if (x + t.frame.size.width + kPad > maxW && x > kPad) { y += kTileH + kRowGap; x = kPad; }
        t.frame = NSMakeRect(x, y, t.frame.size.width, kTileH);
        x += t.frame.size.width + kGap;
        rowW = MAX(rowW, x - kGap + kPad);
        widest = MAX(widest, rowW);
        [rowViews addObject:t];
    }
    CGFloat contentH = (tiles.count ? y + kTileH : y - 2) + kPad;
    if (!tiles.count && note) contentH = kPad * 2 + kBannerH;
    NSTextField *label = nil;
    if (note) {
        label = [NSTextField labelWithString:note];
        label.font = [NSFont systemFontOfSize:11];
        label.textColor = NSColor.secondaryLabelColor;
        [label sizeToFit];
        widest = MAX(widest, label.frame.size.width + 2 * kPad);
    }
    CGFloat w = MIN(MAX(widest, 120), maxW), h = contentH;
    NSView *flipped = [OWBarFlippedView new];
    flipped.frame = NSMakeRect(0, 0, w, h);
    if (label) {
        label.frame = NSMakeRect(kPad, kPad, w - 2 * kPad, kBannerH - 4);
        [flipped addSubview:label];
    }
    for (NSView *v in rowViews) [flipped addSubview:v];
    [_panel setContentSize:NSMakeSize(w, h)];
    _fx.frame = NSMakeRect(0, 0, w, h);
    flipped.frame = _fx.bounds;
    [_fx addSubview:flipped];
}

#pragma mark Placement

- (NSScreen *)screenAtCocoaPoint:(NSPoint)p {
    // Inclusive of the top edge: the pointer sits exactly on it while in the menu bar.
    for (NSScreen *s in NSScreen.screens) {
        NSRect f = s.frame;
        if (p.x >= NSMinX(f) && p.x <= NSMaxX(f) && p.y >= NSMinY(f) && p.y <= NSMaxY(f)) return s;
    }
    return nil;
}

// Global top-left coords of the toggle control item -> Cocoa point, nil screen when unknown.
- (BOOL)iconCocoaPoint:(NSPoint *)out {
    CGRect f = OWDividerFrame(OWSectionHidden);
    if (CGRectIsEmpty(f)) return NO;
    CGFloat primaryH = NSScreen.screens.firstObject.frame.size.height;
    *out = NSMakePoint(CGRectGetMidX(f), primaryH - CGRectGetMidY(f));
    return YES;
}

- (NSScreen *)targetScreen {
    NSString *loc = OWSettingString(@"bar_location");
    NSPoint icon;
    if ([loc isEqualToString:@"icon"] && [self iconCocoaPoint:&icon]) {
        NSScreen *s = [self screenAtCocoaPoint:icon];
        if (s) return s;
    }
    NSScreen *s = [self screenAtCocoaPoint:NSEvent.mouseLocation];
    return s ?: (NSScreen.mainScreen ?: NSScreen.screens.firstObject);
}

- (void)positionPanel {
    NSScreen *screen = [self targetScreen];
    NSRect sf = screen.frame;
    CGFloat w = _panel.frame.size.width, h = _panel.frame.size.height;
    CGFloat topGap = NSMaxY(sf) - NSMaxY(screen.visibleFrame);   // 0 when the menu bar auto-hides
    CGFloat barH = screen.safeAreaInsets.top > 0 ? screen.safeAreaInsets.top
                 : (topGap > 0 ? topGap : NSStatusBar.systemStatusBar.thickness);
    BOOL notch = screen.safeAreaInsets.top > 0;
    NSString *loc = OWSettingString(@"bar_location");
    NSPoint icon = NSZeroPoint;
    BOOL haveIcon = [self iconCocoaPoint:&icon] && NSPointInRect(icon, sf);
    CGFloat x;
    if ([loc isEqualToString:@"mouse"]) {
        x = NSEvent.mouseLocation.x - w / 2;
    } else if ([loc isEqualToString:@"icon"] && haveIcon) {
        x = icon.x - w / 2;
    } else if (notch || !haveIcon) {
        x = NSMaxX(sf) - kScreenMargin - w;          // under the status items, right of the notch
    } else {
        x = icon.x - w / 2;
    }
    CGFloat minX = NSMinX(sf) + kScreenMargin, maxX = NSMaxX(sf) - kScreenMargin - w;
    if (notch && NSMaxX(screen.auxiliaryTopLeftArea) > 0) {
        CGFloat clear = NSMinX(screen.auxiliaryTopRightArea);   // camera housing ends here
        if (clear + w <= NSMaxX(sf) - kScreenMargin && [loc isEqualToString:@"dynamic"]) minX = MAX(minX, clear);
    }
    x = MAX(minX, MIN(x, MAX(maxX, minX)));
    CGFloat y = NSMaxY(sf) - barH - kBelowBar - h;
    [_panel setFrame:NSMakeRect(round(x), round(y), w, h) display:YES];
}

#pragma mark Clicks

- (void)activateTile:(OWBarTile *)tile right:(BOOL)right {
    OWMenuBarItem *item = tile.item;
    [self hide];
    OWClickItem(item, right, ^(NSString *error) {
        if (error) NSLog(@"openwindow-menubar: bar click on %@ failed: %@", item.itemId, error);
    });
}
@end

#pragma mark - Public

BOOL OWBarIsVisible(void) { return OWBarController.shared.visible; }
void OWBarShow(OWSection s) { [OWBarController.shared showSection:s]; }
void OWBarHide(void) { [OWBarController.shared hide]; }
BOOL OWBarHandlesSection(void) { return OWSettingBool(@"use_bar"); }

static BOOL parseSection(NSDictionary *p, OWSection *out, NSString **error) {
    NSString *name = p[@"section"];
    if (!name || [name isKindOfClass:NSNull.class]) { *out = OWSectionHidden; return YES; }
    if (![name isKindOfClass:NSString.class] || !OWSectionFromName(name, out)) {
        *error = [NSString stringWithFormat:@"unknown section '%@'", name];
        return NO;
    }
    if (*out == OWSectionVisible) { *error = @"the bar shows the hidden or always_hidden section"; return NO; }
    return YES;
}

void OWBarInstall(void) {
    OWRegister(@"menubar.bar.show", ^id(NSDictionary *p, NSString **error) {
        OWSection s;
        if (!parseSection(p, &s, error)) return nil;
        OWBarShow(s);
        return @{@"visible": @(OWBarIsVisible())};
    });
    OWRegister(@"menubar.bar.hide", ^id(NSDictionary *p, NSString **error) {
        OWBarHide();
        return @{@"visible": @NO};
    });
    OWRegister(@"menubar.bar.toggle", ^id(NSDictionary *p, NSString **error) {
        OWSection s;
        if (!parseSection(p, &s, error)) return nil;
        if (OWBarIsVisible() && OWBarController.shared.section == s) OWBarHide();
        else OWBarShow(s);
        return @{@"visible": @(OWBarIsVisible())};
    });
}

#ifdef OW_TESTING
NSPanel *OWBarTestPanel(void) { return OWBarController.shared.panel; }
NSUInteger OWBarTestTileCount(void) { return OWBarController.shared.tiles.count; }
void OWBarTestClickTile(NSUInteger i, BOOL right) {
    OWBarTile *t = OWBarController.shared.tiles[i];
    t.onClick(t, right);
}
NSString *OWBarTestTileItemId(NSUInteger i) { return OWBarController.shared.tiles[i].item.itemId; }
void OWBarTestEscape(void) { [OWBarController.shared.panel keyDown:
    [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0 timestamp:0
        windowNumber:OWBarController.shared.panel.windowNumber context:nil characters:@"\e"
        charactersIgnoringModifiers:@"\e" isARepeat:NO keyCode:53]]; }
#endif
