#import <Cocoa/Cocoa.h>
#include <unistd.h>
#import "IceBar.h"
#import "Items.h"
#import "Registry.h"
#import "Sections.h"
#import "Settings.h"
#import "Triggers.h"

// ---- geometry ---------------------------------------------------------------------------

static NSScreen *ScreenAt(NSPoint p) {
    for (NSScreen *s in NSScreen.screens) {
        NSRect f = s.frame;   // inclusive: the pointer can sit exactly on the top edge
        if (p.x >= NSMinX(f) && p.x <= NSMaxX(f) && p.y >= NSMinY(f) && p.y <= NSMaxY(f)) return s;
    }
    return nil;
}

static CGFloat BandHeight(NSScreen *s) {
    CGFloat h = NSMaxY(s.frame) - NSMaxY(s.visibleFrame);
    return h > 1 ? h : NSStatusBar.systemStatusBar.thickness;   // auto-hidden menu bar: visibleFrame is full
}

static BOOL InBand(NSPoint p, NSScreen *s) { return s && p.y >= NSMaxY(s.frame) - BandHeight(s); }

static CGFloat GlobalX(NSRect area, NSScreen *s, BOOL maxEdge) {
    // The auxiliary areas are documented in screen space; tolerate frame-relative values.
    CGFloat off = area.origin.x < NSMinX(s.frame) ? NSMinX(s.frame) : 0;
    return (maxEdge ? NSMaxX(area) : NSMinX(area)) + off;
}

// Right edge of the camera housing's left neighbour region; NaN without a notch.
static CGFloat NotchRight(NSScreen *s) {
    if (s.safeAreaInsets.top <= 0 || NSIsEmptyRect(s.auxiliaryTopRightArea)) return NAN;
    return GlobalX(s.auxiliaryTopRightArea, s, NO);
}

static BOOL OnNotch(NSPoint p, NSScreen *s) {
    if (s.safeAreaInsets.top <= 0 || NSIsEmptyRect(s.auxiliaryTopLeftArea) || NSIsEmptyRect(s.auxiliaryTopRightArea)) return NO;
    return p.x > GlobalX(s.auxiliaryTopLeftArea, s, YES) && p.x < GlobalX(s.auxiliaryTopRightArea, s, NO);
}

// ---- state ------------------------------------------------------------------------------

static NSTimer *gHoverTimer, *gRehideTimer, *gLeaveTimer, *gMenusTimer;
static BOOL gWasInBand, gRevealedByHover, gMenusHidden;
static NSDate *gLastInteraction;
static NSRunningApplication *gPrevApp;

static BOOL Enabled(void) { return OWSettingBool(@"enabled"); }
static BOOL AnyRevealed(void) {
    if (!Enabled()) return NO;
    return OWSettingBool(@"use_bar") ? OWBarIsVisible() : OWSectionIsExpanded(OWSectionHidden);
}

static void Cancel(NSTimer *__strong *t) { [*t invalidate]; *t = nil; }

static NSTimer *After(NSTimeInterval s, void (^b)(void)) {
    NSTimer *t = [NSTimer timerWithTimeInterval:s repeats:NO block:^(NSTimer *x) { b(); }];
    [NSRunLoop.mainRunLoop addTimer:t forMode:NSRunLoopCommonModes];
    return t;
}

// ---- helpers: items, accessibility, menus -----------------------------------------------

static BOOL OnScreen(OWMenuBarItem *it, NSScreen *s) {
    CGRect f = it.frame;
    return f.size.width < s.frame.size.width * 0.5 && f.origin.x >= NSMinX(s.frame) && CGRectGetMaxX(f) <= NSMaxX(s.frame);
}

static NSArray<OWMenuBarItem *> *CachedItems(void) {
    static NSArray *cache;
    static NSDate *at;
    if (!cache || -[at timeIntervalSinceNow] > 0.3) { cache = OWListMenuBarItems(YES); at = [NSDate date]; }
    return cache;
}

// Right edge of the frontmost app's menu titles via Accessibility; NaN when unavailable.
static CGFloat AppMenusRight(NSRunningApplication *app) {
    if (!app || !OWHasAccessibility()) return NAN;
    static pid_t cachedPid;
    static CGFloat cachedVal;
    static NSDate *at;
    if (cachedPid == app.processIdentifier && at && -[at timeIntervalSinceNow] < 1.0) return cachedVal;
    CGFloat result = NAN;
    AXUIElementRef el = AXUIElementCreateApplication(app.processIdentifier);
    AXUIElementSetMessagingTimeout(el, 0.2);
    CFTypeRef bar = NULL;
    if (AXUIElementCopyAttributeValue(el, kAXMenuBarAttribute, &bar) == kAXErrorSuccess && bar) {
        CFTypeRef kids = NULL;
        if (AXUIElementCopyAttributeValue((AXUIElementRef)bar, kAXChildrenAttribute, &kids) == kAXErrorSuccess && kids) {
            for (id k in (__bridge NSArray *)kids) {
                CFTypeRef pos = NULL, size = NULL;
                CGPoint p; CGSize sz;
                AXUIElementRef kid = (__bridge AXUIElementRef)k;
                if (AXUIElementCopyAttributeValue(kid, kAXPositionAttribute, &pos) == kAXErrorSuccess &&
                    AXUIElementCopyAttributeValue(kid, kAXSizeAttribute, &size) == kAXErrorSuccess &&
                    AXValueGetValue((AXValueRef)pos, (AXValueType)kAXValueCGPointType, &p) && AXValueGetValue((AXValueRef)size, (AXValueType)kAXValueCGSizeType, &sz)) {
                    result = isnan(result) ? p.x + sz.width : MAX(result, p.x + sz.width);
                }
                if (pos) CFRelease(pos);
                if (size) CFRelease(size);
            }
            CFRelease(kids);
        }
        CFRelease(bar);
    }
    CFRelease(el);
    cachedPid = app.processIdentifier; cachedVal = result; at = [NSDate date];
    return result;
}

static NSRunningApplication *FrontApp(void) {
    NSRunningApplication *f = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (f.processIdentifier == getpid() && gMenusHidden) return gPrevApp;
    return f;
}

// Left bound of the free region: where the app menus end (or the notch's right edge).
static CGFloat FreeRegionLeft(NSScreen *s) {
    CGFloat notch = NotchRight(s);
    if (!isnan(notch)) return notch;
    CGFloat ax = AppMenusRight(FrontApp());
    if (!isnan(ax)) return ax + 4;
    return NSMinX(s.frame) + s.frame.size.width * 0.55;   // no Accessibility: conservative estimate
}

static BOOL IsEmptySpot(NSPoint p, NSScreen *s) {
    if (!InBand(p, s) || OnNotch(p, s)) return NO;
    CGFloat left = FreeRegionLeft(s), right = NSMaxX(s.frame);
    for (OWMenuBarItem *it in CachedItems()) {
        if (!OnScreen(it, s) || (it.own && it.frame.size.width > 200)) continue;
        if (it.frame.origin.x <= p.x && p.x <= CGRectGetMaxX(it.frame)) return NO;
        if (it.frame.origin.x > left) right = MIN(right, it.frame.origin.x);
    }
    return p.x > left && p.x < right;
}

// Hovering the toggle icon opens the popup too, like Bartender's icon; the rest of the bar needs an empty spot.
static BOOL OverToggle(NSPoint p, NSScreen *s) {
    CGRect f = OWToggleItemFrame();   // global coords, origin top-left
    if (CGRectIsEmpty(f) || !InBand(p, s)) return NO;
    CGFloat primaryH = NSScreen.screens.firstObject.frame.size.height;
    return CGRectContainsPoint(CGRectInset(f, -2, -2), CGPointMake(p.x, primaryH - p.y));
}

static BOOL IsHoverSpot(NSPoint p, NSScreen *s) { return IsEmptySpot(p, s) || OverToggle(p, s); }

static BOOL AnyMenuOpen(void) {
    CGWindowLevel menuLevel = CGWindowLevelForKey(kCGPopUpMenuWindowLevelKey);
    CFArrayRef list = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID);
    BOOL open = NO;
    for (NSDictionary *w in (__bridge NSArray *)list)
        if ([w[(id)kCGWindowLayer] intValue] == menuLevel) { open = YES; break; }
    if (list) CFRelease(list);
    return open;
}

static BOOL MouseOverExpandedRegion(void) {
    NSPoint m = NSEvent.mouseLocation;
    for (NSWindow *w in NSApp.windows)   // our own bar / search panels
        if (w.visible && !w.ignoresMouseEvents && w.level != NSStatusWindowLevel && NSPointInRect(m, w.frame)) return YES;
    NSScreen *s = ScreenAt(m);
    if (!InBand(m, s)) return NO;
    CGFloat leftmost = NSMaxX(s.frame);
    for (OWMenuBarItem *it in OWListMenuBarItems(YES)) {
        if (!OnScreen(it, s) || (it.own && it.frame.size.width > 200)) continue;
        leftmost = MIN(leftmost, it.frame.origin.x);
    }
    return m.x >= leftmost - 4;
}

// ---- collapse / rehide ------------------------------------------------------------------

static void CollapseAll(NSString *reason) {
    OWRevealSection(OWSectionAlwaysHidden, NO, reason);
    OWRevealSection(OWSectionHidden, NO, reason);
}

static void UpdateAppMenus(void);

static void TryCollapse(BOOL smartGuards, NSString *reason);

// (Re)arms the timed rehide so that it fires `rehide_after_secs` after the last interaction.
static void ScheduleRehide(NSTimeInterval delay) {
    Cancel(&gRehideTimer);
    if (!Enabled() || !OWSettingBool(@"auto_rehide") || !AnyRevealed()) return;
    NSString *strategy = OWSettingString(@"rehide_strategy");
    if ([strategy isEqualToString:@"focus_change"]) return;
    NSTimeInterval d = delay > 0 ? delay : OWSettingNumber(@"rehide_after_secs");
    gRehideTimer = After(d, ^{
        gRehideTimer = nil;
        NSTimeInterval elapsed = -[gLastInteraction timeIntervalSinceNow];
        NSTimeInterval total = OWSettingNumber(@"rehide_after_secs");
        if (gLastInteraction && elapsed < total - 0.05) { ScheduleRehide(total - elapsed); return; }
        TryCollapse([OWSettingString(@"rehide_strategy") isEqualToString:@"smart"], @"auto-rehide");
    });
}

static void TryCollapse(BOOL smartGuards, NSString *reason) {
    if (!AnyRevealed()) return;
    BOOL busy = (NSEvent.pressedMouseButtons & 1) != 0;                // never while dragging
    if (smartGuards && !busy) busy = AnyMenuOpen() || MouseOverExpandedRegion();
    if (busy) { ScheduleRehide(1.0); return; }
    CollapseAll(reason);
}

static void SectionsChanged(NSNotification *n) {
    gLastInteraction = [NSDate date];
    if (AnyRevealed()) ScheduleRehide(0);
    else { Cancel(&gRehideTimer); gRevealedByHover = NO; }
    Cancel(&gMenusTimer);
    gMenusTimer = After(0.35, ^{
        UpdateAppMenus();
        gMenusTimer = After(1.0, ^{ gMenusTimer = nil; UpdateAppMenus(); });   // layout can settle late
    });
}

// ---- app menus --------------------------------------------------------------------------

static BOOL ExpandedItemsOverlapMenus(void) {
    NSScreen *s = NSScreen.screens.firstObject;
    if (!s) return NO;
    if (!isnan(NotchRight(s))) return NO;   // menus end at the notch; items never extend over them
    CGFloat edge = AppMenusRight(FrontApp());
    if (isnan(edge)) edge = NSMinX(s.frame) + 600;
    for (OWMenuBarItem *it in OWListMenuBarItems(NO)) {
        if (it.section == OWSectionVisible) continue;
        if (it.hiddenOffscreen || it.frame.origin.x < edge + 8) return YES;
    }
    return NO;
}

static NSMenu *EmptyMainMenu(void) {
    NSMenu *m = [NSMenu new];
    NSMenuItem *app = [NSMenuItem new];
    app.submenu = [NSMenu new];
    [m addItem:app];
    return m;
}

static void RestoreAppMenus(void) {
    if (!gMenusHidden) return;
    gMenusHidden = NO;
    [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
    NSRunningApplication *prev = gPrevApp;
    gPrevApp = nil;
    if (prev && !prev.terminated) [prev activateWithOptions:0];
}

static void HideAppMenus(void) {
    NSRunningApplication *front = NSWorkspace.sharedWorkspace.frontmostApplication;
    if (!front || front.processIdentifier == getpid()) return;
    gPrevApp = front;
    gMenusHidden = YES;
    // A regular, frontmost app owns the menu bar, so the previous app's menu titles disappear.
    NSApp.mainMenu = EmptyMainMenu();
    [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
    [NSApp activate];
}

static void UpdateAppMenus(void) {
    BOOL want = Enabled() && OWSettingBool(@"hide_app_menus") && !OWSettingBool(@"use_bar") &&
                OWSectionIsExpanded(OWSectionHidden) && !OWBarIsVisible() && ExpandedItemsOverlapMenus();
    if (!OWSectionIsExpanded(OWSectionHidden) || !OWSettingBool(@"hide_app_menus") || !Enabled()) want = NO;
    if (want && !gMenusHidden) HideAppMenus();
    else if (!want && gMenusHidden) RestoreAppMenus();
}

// ---- events -----------------------------------------------------------------------------

// Hover popup: while the bar was opened by hover, close it once the pointer has left both the
// menu bar's item area and the popup itself (the 4 pt gap between them is crossed well inside the grace period).
static NSTimer *gWatchTimer;

static void WatchHoverPopup(void) {
    Cancel(&gWatchTimer);
    if (!gRevealedByHover || !OWSettingBool(@"use_bar") || !OWBarIsVisible()) return;
    __block int misses = 0;
    gWatchTimer = [NSTimer timerWithTimeInterval:0.2 repeats:YES block:^(NSTimer *t) {
        if (!gRevealedByHover || !OWBarIsVisible()) { [t invalidate]; gWatchTimer = nil; return; }
        BOOL inside = (NSEvent.pressedMouseButtons & 1) != 0 || MouseOverExpandedRegion();
        misses = inside ? 0 : misses + 1;
        if (misses < 3) return;
        [t invalidate]; gWatchTimer = nil;
        CollapseAll(@"hover left popup");
    }];
    [NSRunLoop.mainRunLoop addTimer:gWatchTimer forMode:NSRunLoopCommonModes];
}

static void RevealHidden(BOOL byHover, NSString *reason) {
    gRevealedByHover = byHover;
    OWRevealSection(OWSectionHidden, YES, reason);
    if (byHover) WatchHoverPopup();
}

static void OnMouseMoved(NSPoint m, NSScreen *s) {
    BOOL inBand = InBand(m, s);
    if (inBand) gLastInteraction = [NSDate date];
    if (inBand) Cancel(&gLeaveTimer);
    if (!inBand && gWasInBand) {
        Cancel(&gHoverTimer);
        if (gRevealedByHover && OWSettingBool(@"auto_rehide") && AnyRevealed()) {
            Cancel(&gLeaveTimer);
            gLeaveTimer = After(0.4, ^{
                gLeaveTimer = nil;
                if (InBand(NSEvent.mouseLocation, ScreenAt(NSEvent.mouseLocation))) return;
                if (gRevealedByHover) TryCollapse(YES, @"hover left");
            });
        }
    }
    gWasInBand = inBand;
    if (!OWSettingBool(@"show_on_hover") || !inBand || AnyRevealed()) { if (!inBand || AnyRevealed()) Cancel(&gHoverTimer); return; }
    if (!IsHoverSpot(m, s)) { Cancel(&gHoverTimer); return; }
    if (gHoverTimer) return;
    gHoverTimer = After(OWSettingNumber(@"hover_delay_ms") / 1000.0, ^{
        gHoverTimer = nil;
        NSPoint now = NSEvent.mouseLocation;
        NSScreen *ns = ScreenAt(now);
        if (OWSettingBool(@"show_on_hover") && !AnyRevealed() && IsHoverSpot(now, ns)) RevealHidden(YES, @"hover");
    });
}

static void OnClick(NSEvent *e, NSPoint m, NSScreen *s) {
    if (!InBand(m, s)) return;
    gLastInteraction = [NSDate date];
    if (!OWSettingBool(@"show_on_click")) return;
    if (e.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagOption | NSEventModifierFlagControl)) return;
    if (!IsEmptySpot(m, s)) return;
    if (AnyRevealed()) CollapseAll(@"empty click");
    else RevealHidden(NO, @"empty click");
}

static void OnScroll(NSEvent *e, NSPoint m, NSScreen *s) {
    if (!InBand(m, s)) return;
    gLastInteraction = [NSDate date];
    if (!OWSettingBool(@"show_on_scroll") || OnNotch(m, s)) return;
    static BOOL consumed;
    static NSDate *lastToggle;
    static double accum;
    if (e.momentumPhase != NSEventPhaseNone) return;
    if (e.phase & (NSEventPhaseBegan | NSEventPhaseMayBegin)) { consumed = NO; accum = 0; }
    if (e.phase & (NSEventPhaseEnded | NSEventPhaseCancelled)) { consumed = NO; accum = 0; return; }
    if (e.phase == NSEventPhaseNone) {   // classic wheel: no phases, so rate-limit instead
        if (lastToggle && -[lastToggle timeIntervalSinceNow] < 0.4) return;
    } else if (consumed) return;
    accum += fabs(e.scrollingDeltaX) + fabs(e.scrollingDeltaY);
    if (accum < 6) return;
    accum = 0; consumed = YES; lastToggle = [NSDate date];
    if (AnyRevealed()) CollapseAll(@"scroll"); else RevealHidden(NO, @"scroll");
}

static void HandleEvent(NSEvent *e) {
    if (!Enabled()) return;
    NSPoint m = NSEvent.mouseLocation;
    NSScreen *s = ScreenAt(m);
    switch (e.type) {
        case NSEventTypeMouseMoved: OnMouseMoved(m, s); break;
        case NSEventTypeLeftMouseDown: OnClick(e, m, s); break;
        case NSEventTypeScrollWheel: OnScroll(e, m, s); break;
        default: break;
    }
}

static void OnSettingsChanged(void) {
    if (!Enabled()) { Cancel(&gHoverTimer); Cancel(&gRehideTimer); Cancel(&gLeaveTimer); }
    if (!OWSettingBool(@"show_on_hover")) Cancel(&gHoverTimer);
    gLastInteraction = [NSDate date];
    ScheduleRehide(0);
    UpdateAppMenus();
}

void OWTriggersInstall(void) {
    NSEventMask mask = NSEventMaskMouseMoved | NSEventMaskLeftMouseDown | NSEventMaskScrollWheel;
    [NSEvent addGlobalMonitorForEventsMatchingMask:mask handler:^(NSEvent *e) { HandleEvent(e); }];
    [NSEvent addLocalMonitorForEventsMatchingMask:mask handler:^NSEvent *(NSEvent *e) { HandleEvent(e); return e; }];

    [NSNotificationCenter.defaultCenter addObserverForName:OWSectionsChangedNotification object:nil queue:nil usingBlock:^(NSNotification *n) { SectionsChanged(n); }];
    [NSNotificationCenter.defaultCenter addObserverForName:OWSettingsChangedNotification object:nil queue:nil
                                                usingBlock:^(NSNotification *n) { OnSettingsChanged(); }];
    [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceDidActivateApplicationNotification object:nil queue:nil
                                                            usingBlock:^(NSNotification *n) {
        NSRunningApplication *app = n.userInfo[NSWorkspaceApplicationKey];
        if (app.processIdentifier == getpid()) return;
        if (gMenusHidden) {   // another app took over: the system restores its menus; go back to accessory
            gMenusHidden = NO;
            gPrevApp = nil;
            [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        }
        if (Enabled() && OWSettingBool(@"auto_rehide") && [OWSettingString(@"rehide_strategy") isEqualToString:@"focus_change"] && AnyRevealed())
            TryCollapse(NO, @"focus change");
        else if (AnyRevealed()) {
            Cancel(&gMenusTimer);
            gMenusTimer = After(0.5, ^{ gMenusTimer = nil; UpdateAppMenus(); });
        }
    }];

    OWRegister(@"menubar.app_menus.toggle", ^id(NSDictionary *params, NSString **error) {
        BOOL next = !OWSettingBool(@"hide_app_menus");
        if (!OWSettingsSet(@{@"hide_app_menus": @(next)}, error)) return nil;
        return @{@"hidden": @(next)};
    });
}
