// Status item enumeration, capture, click and move. Public APIs only:
//  * CGWindowListCopyWindowInfo for frames (items pushed off-screen by a divider stay listed),
//  * Accessibility (AXExtrasMenuBar) to learn which app really owns an item,
//  * ScreenCaptureKit for images, AX press / CGEvent for clicks, Cmd-drag CGEvents for moves.
// macOS 26 hosts every status item window in Control Centre, so the window owner is useless;
// the AX tree of each app is the only public way to map a window back to its app.
#import "Items.h"
#import "ItemsLogic.h"
#import "Registry.h"
#import <ApplicationServices/ApplicationServices.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <mach/mach_time.h>

#pragma mark - Helpers

static NSString *const kBusyError = @"another menu bar item operation is in progress";

static CFAbsoluteTime Now(void) { return CFAbsoluteTimeGetCurrent(); }

static void Pause(NSTimeInterval s) {
    if (CFRunLoopRunInMode(kCFRunLoopDefaultMode, s, false) == kCFRunLoopRunFinished) [NSThread sleepForTimeInterval:s];
}

// Handlers run on the main thread and the server has no deferred replies, so waits pump the run
// loop (timers, event monitors and section animations keep running).
static BOOL PumpUntil(NSTimeInterval timeout, BOOL (^cond)(void)) {
    CFAbsoluteTime end = Now() + timeout;
    while (!cond()) {
        if (Now() >= end) return NO;
        Pause(0.03);
    }
    return YES;
}

static NSArray<NSValue *> *DisplayRects(void) {
    CGDirectDisplayID ids[16];
    uint32_t n = 0;
    NSMutableArray *out = [NSMutableArray array];
    if (CGGetActiveDisplayList(16, ids, &n) != kCGErrorSuccess) return out;
    for (uint32_t i = 0; i < n; i++) [out addObject:[NSValue valueWithRect:CGDisplayBounds(ids[i])]];
    return out;
}

static NSArray<NSNumber *> *DisplayIds(void) {
    CGDirectDisplayID ids[16];
    uint32_t n = 0;
    NSMutableArray *out = [NSMutableArray array];
    if (CGGetActiveDisplayList(16, ids, &n) != kCGErrorSuccess) return out;
    for (uint32_t i = 0; i < n; i++) [out addObject:@(ids[i])];
    return out;
}

BOOL OWHasAccessibility(void) { return AXIsProcessTrusted(); }
BOOL OWHasScreenRecording(void) { return CGPreflightScreenCaptureAccess(); }

#pragma mark - Accessibility ownership

@interface OWAXEntry : NSObject
@property (nonatomic) pid_t pid;
@property (nonatomic, strong) id element;     // AXUIElementRef
@property (nonatomic, copy) NSString *title;
@property (nonatomic) CGRect frame;
@end
@implementation OWAXEntry
@end

static NSMutableDictionary<NSNumber *, OWAXEntry *> *gAXByWindow;   // windowID -> owning AX element
static NSMutableSet<NSNumber *> *gAXAttempted;
static CFAbsoluteTime gAXLastScan;

static NSString *AXString(AXUIElementRef el, CFStringRef attr) {
    CFTypeRef v = NULL;
    if (AXUIElementCopyAttributeValue(el, attr, &v) != kAXErrorSuccess || !v) return @"";
    NSString *s = CFGetTypeID(v) == CFStringGetTypeID() ? [(__bridge NSString *)v copy] : @"";
    CFRelease(v);
    return s ?: @"";
}

static BOOL AXRectOf(AXUIElementRef el, CGRect *out) {
    CFTypeRef p = NULL, s = NULL;
    CGPoint pt = CGPointZero;
    CGSize sz = CGSizeZero;
    BOOL ok = AXUIElementCopyAttributeValue(el, kAXPositionAttribute, &p) == kAXErrorSuccess && p &&
              AXUIElementCopyAttributeValue(el, kAXSizeAttribute, &s) == kAXErrorSuccess && s &&
              AXValueGetValue((AXValueRef)p, (AXValueType)kAXValueTypeCGPoint, &pt) &&
              AXValueGetValue((AXValueRef)s, (AXValueType)kAXValueTypeCGSize, &sz);
    if (p) CFRelease(p);
    if (s) CFRelease(s);
    if (ok) *out = CGRectMake(pt.x, pt.y, sz.width, sz.height);
    return ok;
}

// Menu bar items an app exposes in its AXExtrasMenuBar (status items).
static NSArray<OWAXEntry *> *AXEntriesForPid(pid_t pid) {
    NSMutableArray *out = [NSMutableArray array];
    AXUIElementRef app = AXUIElementCreateApplication(pid);
    if (!app) return out;
    AXUIElementSetMessagingTimeout(app, 0.2f);   // a hung app must not stall enumeration
    CFTypeRef bar = NULL;
    if (AXUIElementCopyAttributeValue(app, CFSTR("AXExtrasMenuBar"), &bar) == kAXErrorSuccess && bar) {
        CFTypeRef kids = NULL;
        if (AXUIElementCopyAttributeValue((AXUIElementRef)bar, kAXChildrenAttribute, &kids) == kAXErrorSuccess && kids) {
            for (id k in (__bridge NSArray *)kids) {
                AXUIElementRef el = (__bridge AXUIElementRef)k;
                OWAXEntry *e = [OWAXEntry new];
                CGRect r;
                if (!AXRectOf(el, &r)) continue;
                e.pid = pid;
                e.element = k;
                e.frame = r;
                NSString *t = AXString(el, kAXTitleAttribute);
                e.title = t.length ? t : AXString(el, kAXDescriptionAttribute);
                [out addObject:e];
            }
            CFRelease(kids);
        }
        CFRelease(bar);
    }
    CFRelease(app);
    return out;
}

static NSArray<OWAXEntry *> *AXScanAllApps(void) {
    NSMutableArray *all = [NSMutableArray array];
    for (NSRunningApplication *a in NSWorkspace.sharedWorkspace.runningApplications) {
        if (a.activationPolicy == NSApplicationActivationPolicyProhibited || a.terminated) continue;
        [all addObjectsFromArray:AXEntriesForPid(a.processIdentifier)];
    }
    return all;
}

static void AXAssign(NSArray<OWAXEntry *> *entries, NSNumber *wid, CGRect wf) {
    for (OWAXEntry *e in entries) {
        if (OWAXFrameMatchesWindow(e.frame, wf)) { gAXByWindow[wid] = e; return; }
    }
}

#pragma mark - Item model

@implementation OWMenuBarItem
- (NSDictionary *)jsonDictionary {
    return @{
        @"id": self.itemId, @"window_id": @(self.windowID), @"pid": @(self.pid), @"owner": self.owner,
        @"bundle_id": self.bundleID ?: NSNull.null, @"title": self.title,
        @"section": OWSectionName(self.section), @"display": @(self.display),
        @"frame": @{@"x": @(self.frame.origin.x), @"y": @(self.frame.origin.y),
                    @"width": @(self.frame.size.width), @"height": @(self.frame.size.height)},
        @"movable": @(self.movable), @"hidden_by_system": @(self.hiddenBySystem), @"own": @(self.own), @"hidden_offscreen": @(self.hiddenOffscreen),
    };
}
@end

static BOOL IsHostBundle(NSString *bundle) {
    return [bundle isEqualToString:@"com.apple.controlcenter"] || [bundle isEqualToString:@"com.apple.systemuiserver"];
}

static BOOL LooksGenerated(NSString *name) {
    NSRegularExpression *re = [NSRegularExpression regularExpressionWithPattern:@"^Item-\\d+$" options:0 error:nil];
    return [re numberOfMatchesInString:name options:0 range:NSMakeRange(0, name.length)] > 0;
}

static BOOL MatchesDivider(CGRect wf, CGRect divider) {
    return OWDividerPresent(divider) && fabs(wf.origin.x - divider.origin.x) < 3 && fabs(CGRectGetMaxX(wf) - CGRectGetMaxX(divider)) < 3;
}

static CGFloat NotchRightEdge(CGDirectDisplayID display) {
    for (NSScreen *s in NSScreen.screens) {
        if ([s.deviceDescription[@"NSScreenNumber"] unsignedIntValue] != display) continue;
        if (s.safeAreaInsets.top <= 0 || NSIsEmptyRect(s.auxiliaryTopRightArea)) return NAN;
        return s.frame.origin.x + NSMinX(s.auxiliaryTopRightArea);
    }
    return NAN;
}

static OWMenuBarItem *BuildItem(NSDictionary *w, CGRect frame, NSArray<NSValue *> *rects, NSArray<NSNumber *> *ids,
                                CGRect hiddenDiv, CGRect ahDiv) {
    CGWindowID wid = [w[(id)kCGWindowNumber] unsignedIntValue];
    pid_t hostPid = [w[(id)kCGWindowOwnerPID] intValue];
    NSString *cgName = w[(id)kCGWindowName] ?: @"";
    NSRunningApplication *host = [NSRunningApplication runningApplicationWithProcessIdentifier:hostPid];
    OWAXEntry *ax = gAXByWindow[@(wid)];
    pid_t pid = hostPid;
    NSRunningApplication *app = host;
    if (ax && IsHostBundle(host.bundleIdentifier ?: @"")) {
        pid = ax.pid;
        app = [NSRunningApplication runningApplicationWithProcessIdentifier:pid];
    }
    NSString *title = ax.title.length ? ax.title : (LooksGenerated(cgName) ? @"" : cgName);
    OWMenuBarItem *it = [OWMenuBarItem new];
    it.windowID = wid;
    it.pid = pid;
    it.itemId = OWMakeItemId(pid, wid);
    it.owner = app.localizedName ?: (w[(id)kCGWindowOwnerName] ?: @"");
    it.bundleID = app.bundleIdentifier;
    it.title = title;
    it.frame = frame;
    NSInteger di = OWDisplayIndexForFrame(frame, rects);
    it.display = di >= 0 && (NSUInteger)di < ids.count ? ids[di].unsignedIntValue : CGMainDisplayID();
    it.hiddenOffscreen = !OWFrameOnScreen(frame, rects);
    it.hiddenBySystem = !it.hiddenOffscreen && OWHiddenByNotch(frame, CGDisplayBounds(it.display), NotchRightEdge(it.display));
    it.own = pid == getpid() || [cgName hasPrefix:@"openwindow.menubar."] || MatchesDivider(frame, hiddenDiv) || MatchesDivider(frame, ahDiv);
    it.movable = !it.own && OWItemIsMovable(it.bundleID, ax.title.length ? ax.title : cgName);
    it.section = OWClassifyFrame(frame, hiddenDiv, ahDiv);
    return it;
}

static NSArray<OWMenuBarItem *> *Enumerate(void) {
    if (!gAXByWindow) { gAXByWindow = [NSMutableDictionary dictionary]; gAXAttempted = [NSMutableSet set]; }
    NSArray<NSValue *> *rects = DisplayRects();
    NSArray<NSNumber *> *ids = DisplayIds();
    NSArray *wins = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionAll, kCGNullWindowID));
    CGRect hiddenDiv = OWDividerFrame(OWSectionHidden), ahDiv = OWDividerFrame(OWSectionAlwaysHidden);
    NSMutableArray<NSDictionary *> *cands = [NSMutableArray array];
    NSMutableArray<NSValue *> *frames = [NSMutableArray array];
    NSMutableSet<NSNumber *> *live = [NSMutableSet set];
    for (NSDictionary *w in wins) {
        if ([w[(id)kCGWindowLayer] intValue] != OWStatusWindowLayer) continue;
        CGRect f;
        if (!CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)w[(id)kCGWindowBounds], &f)) continue;
        BOOL ownProc = [w[(id)kCGWindowOwnerPID] intValue] == getpid();
        if (!OWLooksLikeStatusItem(f, ownProc, w[(id)kCGWindowName], rects)) continue;
        [cands addObject:w];
        [frames addObject:[NSValue valueWithRect:f]];
        [live addObject:w[(id)kCGWindowNumber]];
    }
    [gAXByWindow removeObjectsForKeys:[gAXByWindow.allKeys filteredArrayUsingPredicate:
        [NSPredicate predicateWithBlock:^BOOL(NSNumber *k, id _) { return ![live containsObject:k]; }]]];
    [gAXAttempted intersectSet:live];

    if (AXIsProcessTrusted()) {
        BOOL fresh = NO, stale = Now() - gAXLastScan > 3;
        for (NSDictionary *w in cands) {
            NSNumber *wid = w[(id)kCGWindowNumber];
            if (gAXByWindow[wid]) continue;
            if (![gAXAttempted containsObject:wid]) fresh = YES;
        }
        BOOL unresolved = NO;
        for (NSDictionary *w in cands) if (!gAXByWindow[w[(id)kCGWindowNumber]]) unresolved = YES;
        if ((fresh && Now() - gAXLastScan > 0.2) || (unresolved && stale)) {
            NSArray<OWAXEntry *> *entries = AXScanAllApps();
            for (NSUInteger i = 0; i < cands.count; i++) {
                NSNumber *wid = cands[i][(id)kCGWindowNumber];
                if (!gAXByWindow[wid]) AXAssign(entries, wid, frames[i].rectValue);
                [gAXAttempted addObject:wid];
            }
            gAXLastScan = Now();
        }
    }
    BOOL sr = OWHasScreenRecording();
    NSMutableArray<OWMenuBarItem *> *items = [NSMutableArray array];
    for (NSUInteger i = 0; i < cands.count; i++) {
        OWMenuBarItem *it = BuildItem(cands[i], frames[i].rectValue, rects, ids, hiddenDiv, ahDiv);
        if (!sr && !gAXByWindow[@(it.windowID)]) it.title = @"";
        [items addObject:it];
    }
    [items sortUsingComparator:^NSComparisonResult(OWMenuBarItem *a, OWMenuBarItem *b) {
        NSUInteger da = [ids indexOfObject:@(a.display)], db = [ids indexOfObject:@(b.display)];
        if (da != db) return da < db ? NSOrderedAscending : NSOrderedDescending;
        if (a.frame.origin.x != b.frame.origin.x) return a.frame.origin.x < b.frame.origin.x ? NSOrderedAscending : NSOrderedDescending;
        return a.windowID < b.windowID ? NSOrderedAscending : NSOrderedDescending;
    }];
    return items;
}

static NSArray<OWMenuBarItem *> *gCache;
static CFAbsoluteTime gCacheTime;

static void InvalidateCache(void) { gCache = nil; }

static NSArray<OWMenuBarItem *> *AllItems(void) {
    if (!gCache || Now() - gCacheTime > 0.15) { gCache = Enumerate(); gCacheTime = Now(); }
    return gCache;
}

NSArray<OWMenuBarItem *> *OWListMenuBarItems(BOOL includeOwn) {
    NSArray *all = AllItems();
    if (includeOwn) return all;
    return [all filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(OWMenuBarItem *i, id _) { return !i.own; }]];
}

OWMenuBarItem *OWFindItem(NSString *itemId) {
    for (OWMenuBarItem *i in AllItems()) if ([i.itemId isEqualToString:itemId]) return i;
    return nil;
}

static OWMenuBarItem *FreshItem(OWMenuBarItem *old) {
    InvalidateCache();
    for (OWMenuBarItem *i in AllItems()) if (i.windowID == old.windowID) return i;
    return nil;
}

#pragma mark - Capture

static CGPoint CursorPosition(void);
static CGFloat DisplayTopY(OWMenuBarItem *item);
static OWMenuBarItem *RevealMenuBar(OWMenuBarItem *item);

// Reason strings are the protocol errors.
static CGImageRef CaptureWindowImage(OWMenuBarItem *item, CGFloat *scale, NSString **error) {
    if (!OWHasScreenRecording()) { *error = @"screen recording permission required"; return NULL; }
    __block CGImageRef image = NULL;
    __block NSString *err = nil;
    __block SCWindow *target = nil;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    [SCShareableContent getShareableContentExcludingDesktopWindows:NO onScreenWindowsOnly:NO
                                                 completionHandler:^(SCShareableContent *c, NSError *e) {
        for (SCWindow *w in c.windows) if (w.windowID == item.windowID) target = w;
        if (e) err = e.code == -3801 ? @"screen recording permission required" : e.localizedDescription;
        dispatch_semaphore_signal(sem);
    }];
    if (dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC)) != 0) { *error = @"timed out listing windows for capture"; return NULL; }
    if (err) { *error = err; return NULL; }
    if (!target) { *error = @"item window is not capturable"; return NULL; }

    SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:target];
    CGFloat s = filter.pointPixelScale > 0 ? filter.pointPixelScale : 2;
    SCStreamConfiguration *cfg = [SCStreamConfiguration new];
    cfg.width = (size_t)ceil(target.frame.size.width * s);
    cfg.height = (size_t)ceil(target.frame.size.height * s);
    cfg.showsCursor = NO;
    cfg.pixelFormat = kCVPixelFormatType_32BGRA;
    cfg.shouldBeOpaque = NO;
    if ([cfg respondsToSelector:@selector(setIgnoreShadowsSingleWindow:)]) cfg.ignoreShadowsSingleWindow = YES;
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    [SCScreenshotManager captureImageWithFilter:filter configuration:cfg completionHandler:^(CGImageRef img, NSError *e) {
        if (img) image = CGImageRetain(img);
        else err = e.code == -3801 ? @"screen recording permission required" : (e.localizedDescription ?: @"capture failed");
        dispatch_semaphore_signal(done);
    }];
    if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC)) != 0) { *error = @"capture timed out"; return NULL; }
    if (!image) { *error = err ?: @"capture failed"; return NULL; }
    *scale = s;
    return image;
}

NSImage *OWCaptureItemImageWithReason(OWMenuBarItem *item, NSString **reason) {
    NSString *err = nil;
    CGFloat scale = 2;
    CGImageRef img = CaptureWindowImage(item, &scale, &err);
    if (!img) { if (reason) *reason = err; return nil; }
    NSImage *out = [[NSImage alloc] initWithCGImage:img size:NSMakeSize(CGImageGetWidth(img) / scale, CGImageGetHeight(img) / scale)];
    CGImageRelease(img);
    return out;
}

NSImage *OWCaptureItemImage(OWMenuBarItem *item) { return OWCaptureItemImageWithReason(item, NULL); }

NSDictionary *OWItemImagePayload(OWMenuBarItem *item, NSString **error) {
    NSString *reason = nil;
    // An auto-hidden menu bar parks item windows above the screen where they cannot be captured.
    CGPoint saved = CursorPosition();
    BOOL moved = item.frame.origin.y < DisplayTopY(item) - 1 && OWHasAccessibility();
    if (moved) { OWMenuBarItem *shown = RevealMenuBar(item); if (shown) item = shown; }
    NSImage *img = OWCaptureItemImageWithReason(item, &reason);
    if (moved) CGWarpMouseCursorPosition(saved);
    if (!img) { *error = reason ?: @"capture failed"; return nil; }
    CGImageRef cg = [img CGImageForProposedRect:NULL context:nil hints:nil];
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:cg];
    NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
    if (!png) { *error = @"PNG encoding failed"; return nil; }
    double scale = img.size.width > 0 ? (double)CGImageGetWidth(cg) / img.size.width : 1;
    return @{@"png_base64": [png base64EncodedStringWithOptions:0], @"width": @(CGImageGetWidth(cg)),
             @"height": @(CGImageGetHeight(cg)), @"scale": @(scale)};
}

#pragma mark - Event synthesis

static CGPoint CursorPosition(void) {
    CGEventRef e = CGEventCreate(NULL);
    CGPoint p = CGEventGetLocation(e);
    CFRelease(e);
    return p;
}

static void PostMouse(CGEventType type, CGPoint p, CGMouseButton button, CGEventFlags flags, int64_t clickState, CGPoint delta) {
    CGEventRef e = CGEventCreateMouseEvent(NULL, type, p, button);
    if (!e) return;
    CGEventSetFlags(e, flags);
    if (clickState) CGEventSetIntegerValueField(e, kCGMouseEventClickState, clickState);
    CGEventSetIntegerValueField(e, kCGMouseEventDeltaX, (int64_t)delta.x);
    CGEventSetIntegerValueField(e, kCGMouseEventDeltaY, (int64_t)delta.y);
    CGEventPost(kCGHIDEventTap, e);
    CFRelease(e);
}

static CGFloat DisplayTopY(OWMenuBarItem *item) { return CGDisplayBounds(item.display).origin.y; }

// With "automatically hide the menu bar" the status item windows sit above the screen until the
// cursor touches the top edge. Returns the refreshed item once its window is on the bar.
static OWMenuBarItem *RevealMenuBar(OWMenuBarItem *item) {
    CGFloat top = DisplayTopY(item);
    OWMenuBarItem *cur = FreshItem(item);
    if (!cur) return nil;
    if (cur.frame.origin.y >= top - 1) return cur;
    CGRect db = CGDisplayBounds(cur.display);
    CGFloat x = CGRectGetMidX(cur.frame);
    if (x < db.origin.x || x >= CGRectGetMaxX(db)) x = CGRectGetMidX(db);
    __block OWMenuBarItem *result = nil;
    PumpUntil(1.8, ^BOOL{
        PostMouse(kCGEventMouseMoved, CGPointMake(x, top + 1), kCGMouseButtonLeft, 0, 0, CGPointZero);
        Pause(0.12);
        OWMenuBarItem *f = FreshItem(item);
        if (f && f.frame.origin.y >= top - 1) { result = f; return YES; }
        return NO;
    });
    return result;
}

#pragma mark - Sections handling shared by click and move

typedef struct { BOOL hidden; BOOL ah; } ExpandedByUs;

static BOOL OnScreen(OWMenuBarItem *item) {
    OWMenuBarItem *f = FreshItem(item);
    return f && !f.hiddenOffscreen;
}

// Expands what is needed so `item` is on screen. Records what we changed for restoring.
static BOOL RevealItem(OWMenuBarItem *item, ExpandedByUs *changed) {
    if (!item.hiddenOffscreen) return YES;
    if (!OWSectionIsExpanded(OWSectionHidden)) { OWSetSectionExpanded(OWSectionHidden, YES, @"item access"); changed->hidden = YES; }
    if (item.section == OWSectionAlwaysHidden && !OWSectionIsExpanded(OWSectionAlwaysHidden)) {
        OWSetSectionExpanded(OWSectionAlwaysHidden, YES, @"item access");
        changed->ah = YES;
    }
    return PumpUntil(2.0, ^BOOL{ return OnScreen(item); });
}

static BOOL MenuOpenFor(pid_t pid) {
    NSArray *wins = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    for (NSDictionary *w in wins) {
        if ([w[(id)kCGWindowOwnerPID] intValue] == pid && [w[(id)kCGWindowLayer] intValue] >= 101) return YES;
    }
    return NO;
}

static void RestoreStep(ExpandedByUs changed, pid_t pid, int polls) {
    if (MenuOpenFor(pid) && polls < 120) {   // leave the menu alone for up to 60 s
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 500 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
            RestoreStep(changed, pid, polls + 1);
        });
        return;
    }
    if (changed.ah) OWSetSectionExpanded(OWSectionAlwaysHidden, NO, @"item access done");
    if (changed.hidden) OWSetSectionExpanded(OWSectionHidden, NO, @"item access done");
}

static void Restore(ExpandedByUs changed, pid_t pid) {
    if (!changed.hidden && !changed.ah) return;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 1000 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
        RestoreStep(changed, pid, 0);
    });
}

static BOOL gBusy;

#pragma mark - Click

static OWAXEntry *AXEntryFor(OWMenuBarItem *item, BOOL rescan) {
    OWAXEntry *e = rescan ? nil : gAXByWindow[@(item.windowID)];
    if (e) return e;
    for (OWAXEntry *c in AXEntriesForPid(item.pid)) {
        if (OWAXFrameMatchesWindow(c.frame, item.frame)) { gAXByWindow[@(item.windowID)] = c; return c; }
    }
    return nil;
}

static BOOL AXPerform(OWMenuBarItem *item, BOOL right) {
    for (int attempt = 0; attempt < 2; attempt++) {
        OWAXEntry *e = AXEntryFor(item, attempt == 1);
        if (!e) return NO;
        AXError err = AXUIElementPerformAction((__bridge AXUIElementRef)e.element, right ? CFSTR("AXShowMenu") : kAXPressAction);
        if (err == kAXErrorSuccess) return YES;
    }
    return NO;
}

static NSString *ClickSync(OWMenuBarItem *item, BOOL right) {
    if (!OWHasAccessibility()) return @"accessibility permission required";
    OWMenuBarItem *cur = FreshItem(item);
    if (!cur) return @"item no longer exists";
    ExpandedByUs changed = {NO, NO};
    if (!RevealItem(cur, &changed)) { Restore(changed, cur.pid); return @"item did not become visible"; }
    cur = FreshItem(item);
    if (!cur) { Restore(changed, item.pid); return @"item no longer exists"; }
    BOOL ok = !right && AXPerform(cur, right);
    if (!ok && cur.hiddenBySystem) { Restore(changed, cur.pid); return @"item is hidden by the system (no room left of the notch)"; }
    if (!ok) {
        OWMenuBarItem *shown = RevealMenuBar(cur);
        if (!shown) { Restore(changed, cur.pid); return @"menu bar did not appear"; }
        CGPoint saved = CursorPosition();
        CGPoint c = CGPointMake(CGRectGetMidX(shown.frame), CGRectGetMidY(shown.frame));
        CGMouseButton btn = right ? kCGMouseButtonRight : kCGMouseButtonLeft;
        CGEventType down = right ? kCGEventRightMouseDown : kCGEventLeftMouseDown;
        CGEventType up = right ? kCGEventRightMouseUp : kCGEventLeftMouseUp;
        PostMouse(kCGEventMouseMoved, c, btn, 0, 0, CGPointZero);
        Pause(0.08);
        PostMouse(down, c, btn, 0, 1, CGPointZero);
        Pause(0.05);
        PostMouse(up, c, btn, 0, 1, CGPointZero);
        Pause(0.1);
        CGWarpMouseCursorPosition(saved);
    }
    InvalidateCache();
    Restore(changed, cur.pid);
    return nil;
}

void OWClickItem(OWMenuBarItem *item, BOOL rightButton, void (^done)(NSString *)) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSString *err = kBusyError;
        if (!gBusy) { gBusy = YES; err = ClickSync(item, rightButton); gBusy = NO; }
        if (done) done(err);
    });
}

#pragma mark - Move

static NSInteger IndexOf(NSArray<OWMenuBarItem *> *list, OWMenuBarItem *item) {
    for (NSUInteger i = 0; i < list.count; i++) if (list[i].windowID == item.windowID) return (NSInteger)i;
    return -1;
}

static BOOL MoveSatisfied(OWMenuBarItem *cur, OWSection section, OWMenuBarItem *before, OWMenuBarItem *after) {
    NSArray *list = AllItems();
    NSInteger i = IndexOf(list, cur);
    if (i < 0 || cur.section != section) return NO;
    if (before) { NSInteger b = IndexOf(list, FreshItem(before)); if (b != i + 1) return NO; }
    if (after) { NSInteger a = IndexOf(list, FreshItem(after)); if (a != i - 1) return NO; }
    return YES;
}

static void Drag(CGPoint from, CGPoint to) {
    const CGEventFlags cmd = kCGEventFlagMaskCommand;
    PostMouse(kCGEventMouseMoved, from, kCGMouseButtonLeft, cmd, 0, CGPointZero);
    Pause(0.12);
    PostMouse(kCGEventLeftMouseDown, from, kCGMouseButtonLeft, cmd, 1, CGPointZero);
    Pause(0.15);
    CGFloat dx = to.x - from.x;
    int steps = MAX(8, (int)(fabs(dx) / 5));
    CGPoint prev = from;
    for (int s = 1; s <= steps; s++) {
        CGPoint p = CGPointMake(from.x + dx * s / steps, from.y);
        PostMouse(kCGEventLeftMouseDragged, p, kCGMouseButtonLeft, cmd, 0, CGPointMake(p.x - prev.x, 0));
        prev = p;
        Pause(0.012);
    }
    Pause(0.2);
    PostMouse(kCGEventLeftMouseUp, to, kCGMouseButtonLeft, cmd, 1, CGPointZero);
    Pause(0.35);
}

static NSString *MoveSync(OWMenuBarItem *item, OWSection section, OWMenuBarItem *before, OWMenuBarItem *after) {
    if (!OWHasAccessibility()) return @"accessibility permission required";
    OWMenuBarItem *cur = FreshItem(item);
    if (!cur) return @"item no longer exists";
    if (!cur.movable) return @"item cannot be moved";
    if (cur.hiddenBySystem) return @"item is hidden by the system (no room left of the notch)";
    if (before && after && before.windowID == after.windowID) return @"before and after must differ";
    if ((before && before.windowID == cur.windowID) || (after && after.windowID == cur.windowID)) return @"cannot move an item relative to itself";

    ExpandedByUs changed = {NO, NO};
    NSString *failure = nil;
    CGPoint saved = CursorPosition();
    NSMutableArray<OWMenuBarItem *> *involved = [NSMutableArray arrayWithObject:cur];
    if (before) [involved addObject:before];
    if (after) [involved addObject:after];
    BOOL needHidden = section != OWSectionVisible, needAH = section == OWSectionAlwaysHidden;
    for (OWMenuBarItem *i in involved) {
        needHidden |= i.section != OWSectionVisible;
        needAH |= i.section == OWSectionAlwaysHidden;
    }
    if (needHidden && !OWSectionIsExpanded(OWSectionHidden)) { OWSetSectionExpanded(OWSectionHidden, YES, @"item move"); changed.hidden = YES; }
    if (needAH && !OWSectionIsExpanded(OWSectionAlwaysHidden)) { OWSetSectionExpanded(OWSectionAlwaysHidden, YES, @"item move"); changed.ah = YES; }
    if (changed.hidden || changed.ah) {
        BOOL landed = PumpUntil(2.0, ^BOOL{
            for (OWMenuBarItem *i in involved) if (!OnScreen(i)) return NO;
            return YES;
        });
        if (!landed) failure = @"items did not become visible";
    }

    for (int attempt = 0; !failure && attempt < 3; attempt++) {
        cur = RevealMenuBar(item);
        if (!cur) { failure = @"menu bar did not appear"; break; }
        OWMenuBarItem *b = before ? FreshItem(before) : nil, *a = after ? FreshItem(after) : nil;
        if ((before && !b) || (after && !a)) { failure = @"target item no longer exists"; break; }
        if (MoveSatisfied(cur, section, b, a)) break;
        CGRect bf = b.frame, af = a.frame;
        CGFloat x = 0;
        NSString *err = nil;
        if (!OWMoveTargetX(section, OWDividerFrame(OWSectionHidden), OWDividerFrame(OWSectionAlwaysHidden),
                           b ? &bf : NULL, a ? &af : NULL, &x, &err)) { failure = err; break; }
        CGPoint from = CGPointMake(CGRectGetMidX(cur.frame), CGRectGetMidY(cur.frame));
        if (getenv("OW_ITEMS_DEBUG")) fprintf(stderr, "drag attempt %d from %.0f,%.0f to x=%.0f (cur %s)\n", attempt, from.x, from.y, x, NSStringFromRect(cur.frame).UTF8String);
        Drag(from, CGPointMake(x, from.y));
    }
    if (!failure) {
        OWMenuBarItem *res = FreshItem(item);
        OWMenuBarItem *b = before ? FreshItem(before) : nil, *a = after ? FreshItem(after) : nil;
        if (!res || !MoveSatisfied(res, section, b, a)) failure = @"move did not take effect";
    }
    CGWarpMouseCursorPosition(saved);
    ExpandedByUs restore = changed;
    if (changed.ah) OWSetSectionExpanded(OWSectionAlwaysHidden, NO, @"item move done");
    if (restore.hidden) OWSetSectionExpanded(OWSectionHidden, NO, @"item move done");
    InvalidateCache();
    return failure;
}

void OWMoveItem(OWMenuBarItem *item, OWSection section, OWMenuBarItem *before, OWMenuBarItem *after,
                void (^done)(NSString *)) {
    dispatch_async(dispatch_get_main_queue(), ^{
        NSString *err = kBusyError;
        if (!gBusy) { gBusy = YES; err = MoveSync(item, section, before, after); gBusy = NO; }
        if (done) done(err);
    });
}

#pragma mark - Protocol

static OWMenuBarItem *LookupParam(NSDictionary *p, NSString *key, NSString **error, BOOL required) {
    id v = p[key];
    if (!v || v == NSNull.null) {
        if (required) *error = [NSString stringWithFormat:@"missing parameter: %@", key];
        return nil;
    }
    if (![v isKindOfClass:NSString.class] || !OWParseItemId(v, NULL, NULL)) {
        *error = [NSString stringWithFormat:@"invalid item id for %@", key];
        return nil;
    }
    OWMenuBarItem *i = OWFindItem(v);
    if (!i) *error = [NSString stringWithFormat:@"item not found: %@", v];
    return i;
}

// Handlers already run on the main queue; a nested dispatch_async to it would never run while the
// handler pumps, so they call the synchronous implementations directly.
static NSString *Exclusive(NSString *(^op)(void)) {
    if (gBusy) return kBusyError;
    gBusy = YES;
    NSString *err = op();
    gBusy = NO;
    return err;
}

void OWItemsInstall(void) {
    OWRegister(@"menubar.items", ^id(NSDictionary *p, NSString **error) {
        OWSection want = OWSectionVisible;
        BOOL filter = NO;
        if (p[@"section"] && p[@"section"] != NSNull.null) {
            if (![p[@"section"] isKindOfClass:NSString.class] || !OWSectionFromName(p[@"section"], &want)) {
                *error = @"section must be visible, hidden or always_hidden";
                return nil;
            }
            filter = YES;
        }
        BOOL own = [p[@"include_own"] boolValue];
        NSMutableArray *out = [NSMutableArray array];
        for (OWMenuBarItem *i in OWListMenuBarItems(own)) if (!filter || i.section == want) [out addObject:i.jsonDictionary];
        return out;
    });
    OWRegister(@"menubar.item_image", ^id(NSDictionary *p, NSString **error) {
        OWMenuBarItem *item = LookupParam(p, @"id", error, YES);
        if (!item) return nil;
        return OWItemImagePayload(item, error);
    });
    OWRegister(@"menubar.click", ^id(NSDictionary *p, NSString **error) {
        OWMenuBarItem *item = LookupParam(p, @"id", error, YES);
        if (!item) return nil;
        NSString *button = p[@"button"] ?: @"left";
        if (![button isEqual:@"left"] && ![button isEqual:@"right"]) { *error = @"button must be left or right"; return nil; }
        NSString *err = Exclusive(^NSString *{ return ClickSync(item, [button isEqual:@"right"]); });
        if (err) { *error = err; return nil; }
        return NSNull.null;
    });
    OWRegister(@"menubar.move", ^id(NSDictionary *p, NSString **error) {
        OWMenuBarItem *item = LookupParam(p, @"id", error, YES);
        if (!item) return nil;
        OWMenuBarItem *before = LookupParam(p, @"before", error, NO);
        if (*error) return nil;
        OWMenuBarItem *after = LookupParam(p, @"after", error, NO);
        if (*error) return nil;
        OWSection section = OWSectionVisible;
        if (p[@"section"] && p[@"section"] != NSNull.null) {
            if (![p[@"section"] isKindOfClass:NSString.class] || !OWSectionFromName(p[@"section"], &section)) {
                *error = @"section must be visible, hidden or always_hidden";
                return nil;
            }
        } else if (before || after) {
            section = (before ?: after).section;
        } else {
            *error = @"missing parameter: section";
            return nil;
        }
        for (OWMenuBarItem *n in @[before ?: (id)NSNull.null, after ?: (id)NSNull.null]) {
            if ([n isKindOfClass:OWMenuBarItem.class] && n.section != section) {
                *error = @"before/after item is not in the requested section";
                return nil;
            }
        }
        NSString *err = Exclusive(^NSString *{ return MoveSync(item, section, before, after); });
        if (err) { *error = err; return nil; }
        OWMenuBarItem *moved = FreshItem(item);
        return @{@"item": moved ? moved.jsonDictionary : item.jsonDictionary};
    });
    OWRegister(@"menubar.search", ^id(NSDictionary *p, NSString **error) {
        NSString *q = p[@"query"];
        if (![q isKindOfClass:NSString.class]) { *error = @"missing parameter: query"; return nil; }
        NSMutableArray *out = [NSMutableArray array];
        for (OWMenuBarItem *i in OWListMenuBarItems(NO)) {
            if (OWItemMatchesQuery(i.owner, i.title, i.bundleID, q)) [out addObject:i.jsonDictionary];
        }
        return out;
    });
    OWRegister(@"menubar.permissions.request", ^id(NSDictionary *p, NSString **error) {
        NSString *which = p[@"which"];
        if ([which isEqual:@"accessibility"]) {
            NSDictionary *opts = @{(__bridge NSString *)kAXTrustedCheckOptionPrompt: @YES};
            return @{@"granted": AXIsProcessTrustedWithOptions((__bridge CFDictionaryRef)opts) ? @YES : @NO};
        }
        if ([which isEqual:@"screen_recording"]) return @{@"granted": CGRequestScreenCaptureAccess() ? @YES : @NO};
        *error = @"which must be accessibility or screen_recording";
        return nil;
    });
}
