// Live test of Items.mm against the fixture's dummy status items only (never touches real apps).
// Self-contained: provides minimal stand-ins for Registry and Sections (no dividers => every item
// is "visible"), so it runs without the other helper modules.
// Usage: items_live_test <path-to-ow-fixture>
#import <Cocoa/Cocoa.h>
#import "Items.h"
#import "Registry.h"

#pragma mark stand-ins
static NSMutableDictionary<NSString *, OWHandler> *gHandlers;
void OWRegister(NSString *m, OWHandler h) { if (!gHandlers) gHandlers = [NSMutableDictionary dictionary]; gHandlers[m] = [h copy]; }
OWHandler OWLookup(NSString *m) { return gHandlers[m]; }
NSNotificationName const OWSectionsChangedNotification = @"OWSectionsChanged";
NSString *OWSectionName(OWSection s) { return @[@"visible", @"hidden", @"always_hidden"][s]; }
BOOL OWSectionFromName(NSString *n, OWSection *o) {
    NSUInteger i = [@[@"visible", @"hidden", @"always_hidden"] indexOfObject:n];
    if (i == NSNotFound) return NO;
    *o = (OWSection)i;
    return YES;
}
BOOL OWSectionIsExpanded(OWSection s) { return YES; }
void OWSetSectionExpanded(OWSection s, BOOL e, NSString *r) {}
CGRect OWDividerFrame(OWSection d) { return CGRectZero; }

#pragma mark harness
static int failures = 0;
#define CHECK(cond, ...) do { if (!(cond)) { printf("FAIL line %d: %s  ", __LINE__, #cond); printf(__VA_ARGS__); printf("\n"); failures++; } else { printf("ok: %s\n", #cond); } } while (0)

static id Call(NSString *method, NSDictionary *params, NSString **err) {
    NSString *e = nil;
    id r = OWLookup(method)(params, &e);
    if (err) *err = e;
    return r;
}

static NSDictionary *FindTitle(NSString *title, NSArray *items) {
    for (NSDictionary *i in items) if ([i[@"title"] isEqualToString:title]) return i;
    return nil;
}

static NSArray<NSString *> *FixtureOrder(void) {
    NSMutableArray *out = [NSMutableArray array];
    for (NSDictionary *i in Call(@"menubar.items", @{}, nil)) if ([i[@"title"] hasPrefix:@"FX"]) [out addObject:i[@"title"]];
    return out;
}

static NSString *ReadLog(NSString *path) { return [NSString stringWithContentsOfFile:path encoding:NSUTF8StringEncoding error:nil] ?: @""; }

static void Run(NSString *fixturePath) {
    NSString *logPath = [NSTemporaryDirectory() stringByAppendingPathComponent:@"ow-fixture-test.log"];
    [NSFileManager.defaultManager removeItemAtPath:logPath error:nil];
    NSTask *task = [NSTask new];
    task.executableURL = [NSURL fileURLWithPath:fixturePath];
    task.arguments = @[@"4"];
    task.environment = @{@"OW_FIXTURE_LOG": logPath, @"OW_FIXTURE_LIFETIME": @"120"};
    task.standardOutput = NSFileHandle.fileHandleWithNullDevice;
    NSError *terr = nil;
    if (![task launchAndReturnError:&terr]) { printf("cannot launch fixture: %s\n", terr.description.UTF8String); exit(2); }
    @try {
        for (int i = 0; i < 100 && ![ReadLog(logPath) containsString:@"ready"]; i++) CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, false);
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 1.0, false);
        printf("AX=%d SR=%d\n", OWHasAccessibility(), OWHasScreenRecording());

        NSString *err = nil;
        CFAbsoluteTime t0 = CFAbsoluteTimeGetCurrent();
        NSArray *items = Call(@"menubar.items", @{}, &err);
        printf("enumeration: %zu items in %.0f ms (first call incl. AX scan)\n", items.count, (CFAbsoluteTimeGetCurrent() - t0) * 1000);
        t0 = CFAbsoluteTimeGetCurrent();
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.2, false);
        Call(@"menubar.items", @{}, nil);
        printf("enumeration (warm): %.0f ms\n", (CFAbsoluteTimeGetCurrent() - t0) * 1000 - 200);
        NSMutableArray *fx = [NSMutableArray array];
        for (NSDictionary *i in items) { if ([i[@"title"] hasPrefix:@"FX"]) [fx addObject:i]; }
        CHECK(fx.count == 4, "found %zu", fx.count);
        for (NSDictionary *i in fx) {
            CHECK([i[@"owner"] isEqualToString:@"ow-fixture"] || [i[@"pid"] intValue] == task.processIdentifier, "owner=%s pid=%s", [i[@"owner"] UTF8String], [[i[@"pid"] description] UTF8String]);
            CHECK(([i[@"id"] isEqualToString:[NSString stringWithFormat:@"%d:%@", [i[@"pid"] intValue], i[@"window_id"]]]), "id");
        }
        printf("fixture items: %s\n", [[[fx valueForKey:@"title"] componentsJoinedByString:@","] UTF8String]);
        NSDictionary *fx1 = FindTitle(@"FX1", items), *fx2 = FindTitle(@"FX2", items), *fx4 = FindTitle(@"FX4", items);
        if (!fx1 || !fx2 || !fx4) return;
        CHECK([fx1[@"section"] isEqualToString:@"visible"] && [fx1[@"movable"] boolValue] && ![fx1[@"own"] boolValue], "flags");
        CHECK([fx1[@"hidden_offscreen"] boolValue] == NO, "offscreen flag");

        id filtered = Call(@"menubar.items", @{@"section": @"hidden"}, &err);
        CHECK([filtered count] == 0, "hidden filter");
        Call(@"menubar.items", @{@"section": @"bogus"}, &err);
        CHECK(err != nil, "bad section error: %s", err.UTF8String);

        NSArray *hits = Call(@"menubar.search", @{@"query": @"fx"}, &err);
        CHECK(hits.count == 4, "search fx -> %zu", hits.count);
        hits = Call(@"menubar.search", @{@"query": @"ow-fixture"}, &err);
        CHECK(hits.count >= 4, "search by owner -> %zu", hits.count);
        hits = Call(@"menubar.search", @{@"query": @"no-such-item-zz"}, &err);
        CHECK(hits.count == 0, "search none");

        NSDictionary *img = Call(@"menubar.item_image", @{@"id": fx1[@"id"]}, &err);
        CHECK(img && [img[@"width"] intValue] > 20 && [img[@"scale"] doubleValue] >= 1, "image err=%s", err.UTF8String);
        if (img) {
            NSData *png = [[NSData alloc] initWithBase64EncodedString:img[@"png_base64"] options:0];
            NSBitmapImageRep *rep = [NSBitmapImageRep imageRepWithData:png];
            CHECK(rep && rep.pixelsWide == [img[@"width"] intValue], "png decodes %ldx%ld scale=%s", (long)rep.pixelsWide, (long)rep.pixelsHigh, [[img[@"scale"] description] UTF8String]);
            [png writeToFile:@"/tmp/mb-NativeItems/fx1.png" atomically:YES];
        }
        Call(@"menubar.item_image", @{@"id": @"1:2"}, &err);
        CHECK([err hasPrefix:@"item not found"], "err=%s", err.UTF8String);

        // Click FX2: exactly one click must arrive.
        [Call(@"menubar.click", @{@"id": fx2[@"id"]}, &err) description];
        CHECK(err == nil, "click err=%s", err.UTF8String);
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.6, false);
        NSString *log = ReadLog(logPath);
        CHECK([log containsString:@"click FX2 left count=1"] && ![log containsString:@"count=2"] && ![log containsString:@"click FX1"], "log:\n%s", log.UTF8String);
        // The synthesized paths need the fixture item to be drawn. On a notch Mac whose bar is
        // full macOS never draws them (hidden_by_system): then the contract is a precise error.
        BOOL drawn = ![fx1[@"hidden_by_system"] boolValue];
        printf("fixture drawn on the bar: %s\n", drawn ? "yes" : "NO (hidden by the system, notch overflow)");
        Call(@"menubar.click", @{@"id": fx2[@"id"], @"button": @"right"}, &err);
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.6, false);
        log = ReadLog(logPath);
        if (drawn) CHECK(err == nil && [log containsString:@"click FX2 right count=1"], "right click err=%s log=%s", err.UTF8String, log.UTF8String);
        else CHECK([err containsString:@"hidden by the system"], "right click err=%s", err.UTF8String);

        NSArray *before = FixtureOrder();
        printf("order before: %s\n", [[before componentsJoinedByString:@","] UTF8String]);
        NSDictionary *res = Call(@"menubar.move", @{@"id": fx1[@"id"], @"section": @"visible", @"after": fx4[@"id"]}, &err);
        NSArray *order = FixtureOrder();
        printf("order after: %s (err=%s)\n", [[order componentsJoinedByString:@","] UTF8String], err.UTF8String ?: "none");
        if (drawn) {
            CHECK(res != nil && [order indexOfObject:@"FX1"] == [order indexOfObject:@"FX4"] + 1, "FX1 right after FX4");
            items = Call(@"menubar.items", @{}, nil);
            NSDictionary *c1 = FindTitle(@"FX1", items), *c2 = FindTitle(@"FX2", items);
            res = Call(@"menubar.move", @{@"id": c1[@"id"], @"before": c2[@"id"]}, &err);
            order = FixtureOrder();
            printf("order after 2nd move (err=%s): %s\n", err.UTF8String ?: "none", [[order componentsJoinedByString:@","] UTF8String]);
            CHECK(res != nil && [order indexOfObject:@"FX1"] + 1 == [order indexOfObject:@"FX2"], "FX1 right before FX2");
        } else {
            CHECK(res == nil && [err containsString:@"hidden by the system"], "move err=%s", err.UTF8String);
            CHECK([order isEqualToArray:before], "order unchanged");
            printf("SKIPPED: real Cmd-drag move and synthesized click (fixture items not drawn on this bar)\n");
        }

        // Errors: pinned item cannot move; own/unknown ids.
        for (NSDictionary *i in Call(@"menubar.items", @{}, nil)) {
            if ([i[@"title"] isEqualToString:@"Clock"]) {
                CHECK(![i[@"movable"] boolValue], "clock not movable");
                break;
            }
        }
    } @finally {
        [task terminate];
    }
}

int main(int argc, const char **argv) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        OWItemsInstall();
        NSString *fixture = argc > 1 ? @(argv[1]) : @"ow-fixture";
        dispatch_async(dispatch_get_main_queue(), ^{
            Run(fixture);
            printf(failures ? "%d FAILURES\n" : "live items test passed\n", failures);
            exit(failures ? 1 : 0);
        });
        [app run];
    }
}
