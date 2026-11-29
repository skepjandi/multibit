// Pure-logic tests: settings merge/validate/clamp, colours, spacing validation, login plist.
// Build: cmake --build <dir> --target ow-tests; run the binary (exit 0 = pass).
#import <Cocoa/Cocoa.h>
#import "LoginItem.h"
#import "Registry.h"
#import "Items.h"
#import "ClipboardLogic.h"
#import "Settings.h"
#import "Spacing.h"

// Link-time stand-ins for the modules these units talk to (the real ones need a window server).
void OWRegister(NSString *method, OWHandler handler) {}
OWHandler OWLookup(NSString *method) { return nil; }
NSArray<OWMenuBarItem *> *OWListMenuBarItems(BOOL includeOwn) { return @[]; }

static int failures;
#define CHECK(cond) do { if (!(cond)) { fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond); failures++; } } while (0)

static NSDictionary *Merge(NSDictionary *patch, NSString **err) {
    return OWSettingsMerge(OWSettingsDefaults(), patch, err);
}

static void TestSettings(void) {
    NSString *err = nil;
    NSDictionary *d = OWSettingsDefaults();
    CHECK([d[@"icon"] isEqual:@"chevron"]);
    CHECK([d[@"appearance"][@"border"][@"width"] doubleValue] == 1.0);

    NSDictionary *m = Merge(@{@"show_on_hover": @YES, @"appearance": @{@"shadow": @YES, @"tint": @{@"mode": @"solid"}}}, &err);
    CHECK(m && !err);
    CHECK([m[@"show_on_hover"] boolValue]);
    CHECK([m[@"appearance"][@"shadow"] boolValue]);
    CHECK([m[@"appearance"][@"tint"][@"mode"] isEqual:@"solid"]);
    CHECK([m[@"appearance"][@"tint"][@"color"] isEqual:d[@"appearance"][@"tint"][@"color"]]);   // deep merge keeps siblings
    CHECK([m[@"appearance"][@"border"] isEqual:d[@"appearance"][@"border"]]);

    err = nil;
    CHECK(Merge(@{@"nope": @1}, &err) == nil && [err containsString:@"unknown setting: nope"]);
    err = nil;
    CHECK(Merge(@{@"appearance": @{@"tint": @{@"bogus": @1}}}, &err) == nil && [err containsString:@"appearance.tint.bogus"]);
    err = nil;
    CHECK(Merge(@{@"icon": @"star"}, &err) == nil && [err containsString:@"icon"] && [err containsString:@"chevron"]);
    err = nil;
    CHECK(Merge(@{@"show_on_hover": @"yes"}, &err) == nil && [err containsString:@"show_on_hover"]);
    err = nil;
    CHECK(Merge(@{@"hover_delay_ms": @YES}, &err) == nil);   // a boolean is not a number
    err = nil;
    CHECK(Merge(@{@"appearance": @5}, &err) == nil && [err containsString:@"expected an object"]);
    err = nil;
    CHECK(Merge(@{@"appearance": @{@"tint": @{@"color": @"red"}}}, &err) == nil && [err containsString:@"#RRGGBB"]);

    // clamping and integer rounding
    m = Merge(@{@"hover_delay_ms": @99999, @"rehide_after_secs": @0, @"spacing": @{@"spacing": @40, @"padding": @-3.2},
                @"appearance": @{@"border": @{@"width": @500}}}, &err);
    CHECK([m[@"hover_delay_ms"] intValue] == 5000);
    CHECK([m[@"rehide_after_secs"] intValue] == 1);
    CHECK([m[@"spacing"][@"spacing"] intValue] == 16);
    CHECK([m[@"spacing"][@"padding"] intValue] == 0);
    CHECK([m[@"appearance"][@"border"][@"width"] doubleValue] == 20.0);

    m = Merge(@{@"appearance": @{@"tint": @{@"color": @"#aabbcc"}}}, &err);
    CHECK([m[@"appearance"][@"tint"][@"color"] isEqual:@"#AABBCC"]);

    // base is never mutated
    CHECK([OWSettingsDefaults() isEqualToDictionary:d]);
}

static void TestColor(void) {
    double c[4];
    CHECK(OWParseColor(@"#FF0000", c) && c[0] == 1 && c[1] == 0 && c[2] == 0 && c[3] == 1);
    CHECK(OWParseColor(@"#00ff0080", c) && c[1] == 1 && fabs(c[3] - 128.0 / 255) < 1e-9);
    CHECK(!OWParseColor(@"FF0000", c));
    CHECK(!OWParseColor(@"#FF00", c));
    CHECK(!OWParseColor(@"#GG0000", c));
    CHECK(!OWParseColor(@"#+F0000", c));
    CHECK(!OWParseColor(@"#0xFF00", c));
    CHECK(!OWParseColor(@"#FF0000FFF", c));
}

static void TestSpacing(void) {
    CHECK(OWSpacingValidate(@6, @6) == nil);
    CHECK(OWSpacingValidate(@0, @16) == nil);
    CHECK([OWSpacingValidate(@17, @6) containsString:@"spacing"]);
    CHECK([OWSpacingValidate(@6, @-1) containsString:@"padding"]);
    CHECK(OWSpacingValidate(@6.5, @6) != nil);
    CHECK(OWSpacingValidate(@"6", @6) != nil);
    CHECK(OWSpacingValidate(@YES, @6) != nil);
    CHECK(OWSpacingShouldSkip(@"com.apple.finder", @"/System/Library/CoreServices/Finder.app", NO));
    CHECK(OWSpacingShouldSkip(@"com.foo.bar", nil, NO));
    CHECK(OWSpacingShouldSkip(@"com.foo.bar", @"/Applications/Foo.app", YES));
    CHECK(!OWSpacingShouldSkip(@"com.foo.bar", @"/Applications/Foo.app", NO));
}

static void TestLoginPlist(void) {
    NSDictionary *p = OWLoginItemPlist(@"/opt/ow/multibit-menubar");
    CHECK([p[@"Label"] isEqual:@"io.github.skepjandi.multibit.menubar"]);
    CHECK([p[@"ProgramArguments"] isEqual:@[@"/opt/ow/multibit-menubar"]]);
    CHECK([p[@"RunAtLoad"] boolValue] && ![p[@"KeepAlive"] boolValue]);
    CHECK([p[@"ProcessType"] isEqual:@"Interactive"]);

    NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSUUID UUID].UUIDString];
    NSString *err = nil;
    NSString *path = OWLoginItemWritePlist(dir, @"/opt/ow/multibit-menubar", &err);
    CHECK(path && !err);
    if (path) {
        NSTask *t = [NSTask new];
        t.executableURL = [NSURL fileURLWithPath:@"/usr/bin/plutil"];
        t.arguments = @[@"-lint", path];
        t.standardOutput = NSFileHandle.fileHandleWithNullDevice;
        [t launchAndReturnError:nil];
        [t waitUntilExit];
        CHECK(t.terminationStatus == 0);
        NSDictionary *back = [NSDictionary dictionaryWithContentsOfFile:path];
        CHECK([back isEqualToDictionary:p]);
    }
    [NSFileManager.defaultManager removeItemAtPath:dir error:nil];
}

static void TestLoadSave(void) {
    NSString *dir = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSUUID UUID].UUIDString];
    setenv("MULTIBIT_MENUBAR_DATA_DIR", dir.UTF8String, 1);
    [NSFileManager.defaultManager createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:nil];
    [@"{ not json" writeToFile:[dir stringByAppendingPathComponent:@"menubar.json"] atomically:YES encoding:NSUTF8StringEncoding error:nil];
    OWSettingsInstall();   // corrupt file: defaults + error, no crash
    CHECK(OWSettingsLoadError() != nil);
    CHECK([OWSettingsCurrent() isEqualToDictionary:OWSettingsDefaults()]);
    NSString *err = nil;
    CHECK(OWSettingsSet(@{@"icon": @"dot"}, &err));
    CHECK([OWSettingString(@"icon") isEqual:@"dot"]);
    NSData *d = [NSData dataWithContentsOfFile:[dir stringByAppendingPathComponent:@"menubar.json"]];
    NSDictionary *disk = d ? [NSJSONSerialization JSONObjectWithData:d options:0 error:nil] : nil;
    CHECK([disk[@"icon"] isEqual:@"dot"]);
    CHECK(!OWSettingsSet(@{@"icon": @"nope"}, &err));
    CHECK([OWSettingString(@"icon") isEqual:@"dot"]);   // failed set changes nothing
    [NSFileManager.defaultManager removeItemAtPath:dir error:nil];
}

static void TestClipboardLogic(void) {
    CHECK([OWClipboardPreviewLine(@"  a\n\n\tb   c \n") isEqual:@"a b c"]);
    CHECK([OWClipboardPreviewLine(@"\n\n") isEqual:@""]);
    CHECK(OWClipboardQuickRow(@"1") == 0 && OWClipboardQuickRow(@"9") == 8);
    CHECK(OWClipboardQuickRow(@"0") == -1 && OWClipboardQuickRow(@"p") == -1 && OWClipboardQuickRow(@"12") == -1);
}

int main(void) {
    @autoreleasepool {
        TestSettings();
        TestColor();
        TestSpacing();
        TestLoginPlist();
        TestLoadSave();
        TestClipboardLogic();
    }
    if (failures) { fprintf(stderr, "%d check(s) failed\n", failures); return 1; }
    printf("ow-tests: all checks passed\n");
    return 0;
}
