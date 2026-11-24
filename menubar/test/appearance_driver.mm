// Test driver for Appearance.mm (not shipped). Stubs the Settings/Items/Sections symbols so the
// overlay can be exercised alone, with dummy status items of its own.
// Build: clang++ -std=c++17 -fobjc-arc -ObjC++ -Isrc test/appearance_driver.mm src/Appearance.mm \
//   -framework Cocoa -framework QuartzCore -o /tmp/mb-appearance-driver
#import <Cocoa/Cocoa.h>
#import "Appearance.h"
#import "Items.h"
#import "Sections.h"
#import "Settings.h"

NSNotificationName const OWSettingsChangedNotification = @"OWTestSettingsChanged";
NSNotificationName const OWSectionsChangedNotification = @"OWTestSectionsChanged";
static NSDictionary *gSettings;
NSDictionary *OWSettingsCurrent(void) { return gSettings; }

static NSMutableArray<NSStatusItem *> *gItems;
NSArray<OWMenuBarItem *> *OWListMenuBarItems(BOOL) {
    NSMutableArray *out = [NSMutableArray array];
    NSArray *info = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    for (NSDictionary *w in info) {
        // Real third-party status windows stand in for items (our dummy ones are pushed off by the notch).
        if ([w[(id)kCGWindowOwnerPID] intValue] == getpid() || [w[(id)kCGWindowLayer] intValue] != kCGStatusWindowLevel) continue;
        OWMenuBarItem *it = [OWMenuBarItem new];
        CGRect r; CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)w[(id)kCGWindowBounds], &r);
        if (r.size.width >= 500) continue;
        it.frame = r; it.display = CGMainDisplayID();
        [out addObject:it];
    }
    return out;
}
@implementation OWMenuBarItem
- (NSDictionary *)jsonDictionary { return @{}; }
@end

static NSDictionary *App(NSDictionary *a) { return @{@"appearance": a}; }
static void Apply(NSDictionary *a) {
    gSettings = App(a);
    [NSNotificationCenter.defaultCenter postNotificationName:OWSettingsChangedNotification object:nil];
}

static void Report(const char *name, BOOL capture) {
    NSArray *info = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly, kCGNullWindowID));
    int ours = 0, i = 0, firstOverlay = -1, firstStatus = -1;
    for (NSDictionary *w in info) {
        if ([w[(id)kCGWindowOwnerPID] intValue] == getpid()) {
            int layer = [w[(id)kCGWindowLayer] intValue];
            NSDictionary *b = w[(id)kCGWindowBounds];
            CGRect r; CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)b, &r);
            if (layer == kCGStatusWindowLevel && r.size.width < 500) { if (firstStatus < 0) firstStatus = i; }
            else { ours++; if (firstOverlay < 0) firstOverlay = i; }
            printf("  [%s] z=%d layer=%d alpha=%.2f bounds=%s\n", name, i, layer, [w[(id)kCGWindowAlpha] doubleValue],
                   b.description.UTF8String);
        }
        i++;
    }
    if (getenv("OW_DUMP")) { int k = 0; for (NSDictionary *w in info) { if (k++ > 24) break; CGRect r; CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)w[(id)kCGWindowBounds], &r);
        printf("   z=%d layer=%d pid=%d owner=%s alpha=%.2f (%.0f,%.0f %.0fx%.0f)\n", k - 1, [w[(id)kCGWindowLayer] intValue], [w[(id)kCGWindowOwnerPID] intValue], [w[(id)kCGWindowOwnerName] UTF8String], [w[(id)kCGWindowAlpha] doubleValue], r.origin.x, r.origin.y, r.size.width, r.size.height); } }
    // Any status item (any process) in front of our overlay?
    int frontOfOverlay = 0;
    for (NSDictionary *w in info) { if ([w[(id)kCGWindowOwnerPID] intValue] == getpid() && [w[(id)kCGWindowLayer] intValue] == kCGStatusWindowLevel) { CGRect r; CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)w[(id)kCGWindowBounds], &r); if (r.size.width >= 500) break; } if ([w[(id)kCGWindowLayer] intValue] == kCGStatusWindowLevel) frontOfOverlay++; }
    printf("[%s] status windows in front of overlay=%d\n", name, frontOfOverlay);
    printf("[%s] overlay windows=%d overlayZ=%d statusZ=%d statusAboveOverlay=%s\n", name, ours, firstOverlay, firstStatus,
           (ours && firstStatus >= 0) ? (firstStatus < firstOverlay ? "YES" : "NO") : "n/a");
    fflush(stdout);
    if (capture) {
        NSRect f = NSScreen.mainScreen.frame;
        NSString *cmd = [NSString stringWithFormat:@"screencapture -x -R0,0,%d,60 /tmp/mb-appearance-%s.png", (int)f.size.width, name];
        system(cmd.UTF8String);
    }
}

int main(void) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        gItems = [NSMutableArray array];
        for (NSString *t in @[@"A", @"BB", @"CCC"]) {
            NSStatusItem *si = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
            si.button.title = t;
            [gItems addObject:si];
        }
        gSettings = App(@{});
        // OW_REVEAL=1: park the pointer at the top edge so an auto-hidden menu bar slides in
        // (restored on exit). Otherwise set OPENWINDOW_MENUBAR_APPEARANCE_FORCE=1.
        static CGPoint saved = CGEventGetLocation(CGEventCreate(NULL));
        if (getenv("OW_REVEAL")) {
            CGPoint top = CGPointMake(NSScreen.mainScreen.frame.size.width / 2, 0);
            CGWarpMouseCursorPosition(top);
            CGEventRef mv = CGEventCreateMouseEvent(NULL, kCGEventMouseMoved, top, kCGMouseButtonLeft);
            CGEventPost(kCGHIDEventTap, mv);
            atexit_b(^{ CGWarpMouseCursorPosition(saved); });
        }
        OWAppearanceInstall();

        NSDictionary *none = @{@"mode": @"none"};
        NSArray *cases = @[
            @[@"default", @{}],
            @[@"solid", @{@"tint": @{@"mode": @"solid", @"color": @"#FF000080"}}],
            @[@"opaque", @{@"tint": @{@"mode": @"solid", @"color": @"#FF00FFFF"}}],
            @[@"gradient", @{@"tint": @{@"mode": @"gradient", @"color": @"#0040FFC0", @"color2": @"#FF00A0C0"}}],
            @[@"full-round", @{@"tint": @{@"mode": @"solid", @"color": @"#20A060D0"}, @"shape": @{@"mode": @"full", @"end_caps": @"round", @"leading_margin": @8, @"trailing_margin": @8}}],
            @[@"split-round-shadow-border", @{@"tint": @{@"mode": @"gradient", @"color": @"#303040E0", @"color2": @"#704060E0"}, @"shadow": @YES,
                @"border": @{@"enabled": @YES, @"color": @"#FFFFFFA0", @"width": @1.0},
                @"shape": @{@"mode": @"split", @"end_caps": @"round", @"leading_margin": @6, @"trailing_margin": @6}}],
            @[@"split-square", @{@"tint": @{@"mode": @"solid", @"color": @"#202020E0"}, @"border": @{@"enabled": @YES, @"color": @"#FF8000FF", @"width": @1.0},
                @"shape": @{@"mode": @"split", @"end_caps": @"square"}}],
            @[@"shadow-border-only", @{@"shadow": @YES, @"border": @{@"enabled": @YES, @"color": @"#FFFFFFFF", @"width": @1.0}}],
            @[@"cleared", @{@"shape": @{@"mode": @"full"}, @"tint": none}],
        ];
        __block NSUInteger idx = 0;
        __block void (^step)(void);
        step = ^{
            if (idx >= cases.count) { printf("done\n"); [app terminate:nil]; return; }
            NSArray *c = cases[idx++];
            const char *only = getenv("OW_ONLY");   // run a single named case (plus the final clear)
            if (only && strcmp(only, [c[0] UTF8String]) != 0 && idx < cases.count) { step(); return; }
            if (getenv("OW_REVEAL")) CGWarpMouseCursorPosition(CGPointMake(NSScreen.mainScreen.frame.size.width / 2, 0));
            Apply(c[1]);
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.8 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
                Report([c[0] UTF8String], idx > 1 && idx < cases.count);
                step();
            });
        };
        dispatch_async(dispatch_get_main_queue(), step);
        [app run];
    }
    return 0;
}
