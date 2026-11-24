// Standalone test for the bar and the search panel (no helper process, no real menu bar items).
// Links IceBar.mm and SearchPanel.mm compiled with -DOW_TESTING against the fakes below; see
// bar_test.sh. Shows real panels briefly on the current display, then removes them.
#import <Cocoa/Cocoa.h>
#import "IceBar.h"
#import "Items.h"
#import "Registry.h"
#import "Settings.h"
#import "SearchPanel.h"

// ---- test hooks exported by the modules under OW_TESTING
NSPanel *OWBarTestPanel(void);
NSUInteger OWBarTestTileCount(void);
void OWBarTestClickTile(NSUInteger i, BOOL right);
NSString *OWBarTestTileItemId(NSUInteger i);
void OWBarTestEscape(void);
void OWSearchTestShow(void);
BOOL OWSearchTestVisible(void);
void OWSearchTestSetQuery(NSString *q);
NSArray<NSString *> *OWSearchTestResultIds(void);
void OWSearchTestSelect(NSInteger i);
NSPanel *OWSearchTestPanel(void);
BOOL OWSearchTestKey(unsigned short code, BOOL cmd);

// ---- fakes for modules owned by others
NSNotificationName const OWSectionsChangedNotification = @"fake";
static NSMutableDictionary<NSString *, OWHandler> *gHandlers;
static NSMutableDictionary *gSettings;
static BOOL gScreenRecording = YES;
static NSMutableArray<NSString *> *gClicks;
static NSArray<OWMenuBarItem *> *gItems;

void OWRegister(NSString *m, OWHandler h) { gHandlers[m] = h; }
OWHandler OWLookup(NSString *m) { return gHandlers[m]; }
BOOL OWSettingBool(NSString *p) { return [gSettings[p] boolValue]; }
double OWSettingNumber(NSString *p) { return [gSettings[p] doubleValue]; }
NSString *OWSettingString(NSString *p) { return gSettings[p]; }
NSString *OWSectionName(OWSection s) { return @[@"visible", @"hidden", @"always_hidden"][s]; }
BOOL OWSectionFromName(NSString *n, OWSection *o) {
    for (int i = 0; i < 3; i++) if ([OWSectionName((OWSection)i) isEqualToString:n]) { *o = (OWSection)i; return YES; }
    return NO;
}
CGRect OWDividerFrame(OWSection d) { return CGRectZero; }
BOOL OWHasScreenRecording(void) { return gScreenRecording; }
NSArray<OWMenuBarItem *> *OWListMenuBarItems(BOOL own) { return gItems; }
NSImage *OWCaptureItemImage(OWMenuBarItem *it) {
    if (!gScreenRecording) return nil;
    NSImage *im = [[NSImage alloc] initWithSize:NSMakeSize(it.frame.size.width, 24)];
    [im lockFocus];   // bitmap-backed like a real capture
    [NSColor.whiteColor setFill];
    NSRectFill(NSMakeRect(6, 6, it.frame.size.width - 12, 12));
    [im unlockFocus];
    return im;
}
void OWClickItem(OWMenuBarItem *it, BOOL right, void (^done)(NSString *)) {
    [gClicks addObject:[NSString stringWithFormat:@"%@:%@", it.itemId, right ? @"right" : @"left"]];
    if (done) done(nil);
}
@implementation OWMenuBarItem
- (NSDictionary *)jsonDictionary { return @{}; }
@end

static int failures = 0;
#define CHECK(cond, ...) do { if (!(cond)) { failures++; printf("FAIL %s:%d %s ", __FILE__, __LINE__, #cond); printf(__VA_ARGS__); printf("\n"); } \
    else printf("ok   %s\n", #cond); } while (0)

static void spin(double secs) { [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:secs]]; }

static OWMenuBarItem *mk(NSString *owner, NSString *title, OWSection s, CGFloat w) {
    static int n = 100;
    OWMenuBarItem *it = [OWMenuBarItem new];
    it.windowID = n++; it.pid = getpid(); it.itemId = [NSString stringWithFormat:@"%d:%u", getpid(), it.windowID];
    it.owner = owner; it.title = title; it.section = s; it.frame = CGRectMake(0, 0, w, 24);
    it.bundleID = @"test.bundle"; it.movable = YES;
    return it;
}

static NSArray *call(NSString *method, NSDictionary *params, NSString **err) {
    NSString *e = nil;
    id r = OWLookup(method)(params ?: @{}, &e);
    if (err) *err = e;
    return r;
}
static BOOL visibleResult(id r) { return [r[@"visible"] boolValue]; }

static void barTests(void) {
    NSString *err = nil;
    pid_t frontBefore = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
    id r = call(@"menubar.bar.show", @{}, &err);
    CHECK(r && visibleResult(r), "err=%s", err.UTF8String);
    CHECK(OWBarIsVisible(), "");
    spin(0.3);
    NSPanel *p = OWBarTestPanel();
    CHECK(p.isVisible, "");
    CHECK(p.level == NSStatusWindowLevel && p.level > NSNormalWindowLevel, "level %ld", (long)p.level);
    CHECK(p.styleMask & NSWindowStyleMaskNonactivatingPanel, "");
    CHECK(OWBarTestTileCount() == 2, "tiles %lu", (unsigned long)OWBarTestTileCount());
    NSScreen *mouseScreen = nil;
    for (NSScreen *s in NSScreen.screens) { NSRect f = s.frame; NSPoint m = NSEvent.mouseLocation;
        if (m.x >= NSMinX(f) && m.x <= NSMaxX(f) && m.y >= NSMinY(f) && m.y <= NSMaxY(f)) mouseScreen = s; }
    CHECK(mouseScreen && NSContainsRect(mouseScreen.frame, p.frame), "panel not inside mouse screen");
    CGFloat barH = mouseScreen.safeAreaInsets.top > 0 ? mouseScreen.safeAreaInsets.top : (NSMaxY(mouseScreen.frame) - NSMaxY(mouseScreen.visibleFrame));
    CHECK(NSMaxY(p.frame) <= NSMaxY(mouseScreen.frame) - barH + 0.5, "panel top %.0f overlaps menu bar (bar %.0f)", NSMaxY(p.frame), barH);
    CHECK(NSMaxY(p.frame) >= NSMaxY(mouseScreen.frame) - barH - 20, "panel too far below menu bar");
    CHECK(NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier == frontBefore, "frontmost app changed");
    printf("     bar frame %s key=%d\n", NSStringFromRect(p.frame).UTF8String, p.isKeyWindow);

    // Click a tile -> forwards to the right item, bar dismisses.
    [gClicks removeAllObjects];
    NSString *second = OWBarTestTileItemId(1);
    OWBarTestClickTile(1, NO);
    CHECK([gClicks isEqualToArray:@[[second stringByAppendingString:@":left"]]], "%s", gClicks.description.UTF8String);
    CHECK(!OWBarIsVisible() && !p.isVisible, "bar still visible after click");

    // Right click variant.
    call(@"menubar.bar.show", @{@"section": @"hidden"}, &err); spin(0.1);
    [gClicks removeAllObjects];
    OWBarTestClickTile(0, YES);
    CHECK(gClicks.count == 1 && [gClicks[0] hasSuffix:@":right"], "%s", gClicks.description.UTF8String);

    // Escape dismisses.
    call(@"menubar.bar.show", @{}, &err); spin(0.1);
    OWBarTestEscape();
    CHECK(!OWBarIsVisible(), "escape did not dismiss");

    // Always-hidden section and toggle.
    r = call(@"menubar.bar.show", @{@"section": @"always_hidden"}, &err);
    CHECK(visibleResult(r) && OWBarTestTileCount() == 1, "tiles %lu", (unsigned long)OWBarTestTileCount());
    r = call(@"menubar.bar.toggle", @{@"section": @"hidden"}, &err);
    CHECK(visibleResult(r) && OWBarTestTileCount() == 2, "switching section via toggle");
    r = call(@"menubar.bar.toggle", @{@"section": @"hidden"}, &err);
    CHECK(!visibleResult(r), "toggle should hide");
    r = call(@"menubar.bar.hide", @{}, &err);
    CHECK(r && !visibleResult(r), "");
    call(@"menubar.bar.show", @{@"section": @"visible"}, &err);
    CHECK(err != nil && !OWBarIsVisible(), "visible section must be rejected");
    call(@"menubar.bar.show", @{@"section": @"nope"}, &err);
    CHECK(err != nil, "");

    // List change while visible is picked up by the poll (1 s).
    call(@"menubar.bar.show", @{}, &err);
    NSArray *old = gItems;
    gItems = [old arrayByAddingObject:mk(@"Late", @"late", OWSectionHidden, 30)];
    spin(1.6);
    CHECK(OWBarTestTileCount() == 3, "poll did not add tile (%lu)", (unsigned long)OWBarTestTileCount());
    gItems = old;
    OWBarHide();

    // Placeholder mode without Screen Recording: banner + tiles.
    gScreenRecording = NO;
    call(@"menubar.bar.show", @{}, &err); spin(0.2);
    BOOL banner = NO;
    NSMutableArray *stack = [NSMutableArray arrayWithObject:OWBarTestPanel().contentView];
    while (stack.count) {
        NSView *v = stack.lastObject; [stack removeLastObject];
        if ([v isKindOfClass:NSTextField.class] && [((NSTextField *)v).stringValue isEqualToString:@"Grant Screen Recording to see item images"]) banner = YES;
        [stack addObjectsFromArray:v.subviews];
    }
    CHECK(banner && OWBarTestTileCount() == 2, "banner=%d tiles=%lu", banner, (unsigned long)OWBarTestTileCount());
    spin(0.4);
    system("screencapture -x /tmp/mb-bar-placeholder.png");
    OWBarHide();
    gScreenRecording = YES;

    call(@"menubar.bar.show", @{}, &err); spin(0.3);
    system("screencapture -x /tmp/mb-bar-images.png");

    OWBarHide();
    CHECK(!OWBarTestPanel().isVisible, "");
}

static void searchTests(void) {
    OWSearchTestShow();
    spin(0.3);
    NSPanel *p = OWSearchTestPanel();
    CHECK(p.isVisible && OWSearchTestVisible(), "");
    CHECK(p.styleMask & NSWindowStyleMaskNonactivatingPanel, "");
    CHECK(OWSearchTestResultIds().count == 4, "count %lu", (unsigned long)OWSearchTestResultIds().count);
    system("screencapture -x /tmp/mb-search-all.png");

    OWSearchTestSetQuery(@"ALI");
    CHECK(OWSearchTestResultIds().count == 1 && [OWSearchTestResultIds()[0] isEqualToString:gItems[0].itemId], "owner match, case-insensitive");
    OWSearchTestSetQuery(@"battery");
    CHECK(OWSearchTestResultIds().count == 1 && [OWSearchTestResultIds()[0] isEqualToString:gItems[2].itemId], "title match");
    OWSearchTestSetQuery(@"zzz");
    CHECK(OWSearchTestResultIds().count == 0, "");
    OWSearchTestSetQuery(@"");
    CHECK(OWSearchTestResultIds().count == 4, "");

    // Keyboard: down twice -> third item, Return clicks left.
    [gClicks removeAllObjects];
    OWSearchTestKey(125, NO); OWSearchTestKey(125, NO);
    OWSearchTestKey(36, NO);
    CHECK([gClicks isEqualToArray:@[[gItems[2].itemId stringByAppendingString:@":left"]]], "%s", gClicks.description.UTF8String);
    CHECK(!OWSearchTestVisible(), "return should dismiss");

    OWSearchTestShow(); spin(0.1);
    [gClicks removeAllObjects];
    OWSearchTestSetQuery(@"bob");
    OWSearchTestKey(36, YES);
    CHECK(gClicks.count == 1 && [gClicks[0] hasSuffix:@":right"] && [gClicks[0] hasPrefix:gItems[1].itemId], "%s", gClicks.description.UTF8String);

    OWSearchTestShow(); spin(0.1);
    OWSearchTestKey(126, NO);   // up at top stays on first
    OWSearchTestKey(53, NO);
    CHECK(!OWSearchTestVisible() && !p.isVisible, "escape");
    NSString *e0 = nil;
    id r = OWLookup(@"menubar.search.show")(@{}, &e0);
    CHECK(r == [NSNull null] && OWSearchTestVisible(), "");
    OWLookup(@"menubar.search.hide")(@{}, &e0);
    CHECK(!OWSearchTestVisible(), "");
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        gHandlers = [NSMutableDictionary dictionary];
        gClicks = [NSMutableArray array];
        gSettings = [@{@"auto_rehide": @YES, @"rehide_after_secs": @15, @"bar_location": @"dynamic", @"use_bar": @YES} mutableCopy];
        gItems = @[mk(@"Alice Sync", @"", OWSectionHidden, 30), mk(@"Bob", @"Bob Clock", OWSectionHidden, 60),
                   mk(@"Power", @"Battery", OWSectionAlwaysHidden, 40), mk(@"Visible App", @"", OWSectionVisible, 28)];
        OWBarInstall();
        OWSearchPanelInstall();
        CHECK(OWBarHandlesSection(), "");
        barTests();
        searchTests();
        printf(failures ? "FAILED (%d)\n" : "ALL PASSED\n", failures);
    }
    return failures ? 1 : 0;
}
