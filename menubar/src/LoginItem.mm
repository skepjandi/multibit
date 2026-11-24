#import <Cocoa/Cocoa.h>
#include <mach-o/dyld.h>
#include <unistd.h>
#import "LoginItem.h"
#import "Settings.h"

NSString *const OWLoginItemLabel = @"io.github.skepjandi.openwindow.menubar";
static NSString *gLastAction = @"none";

BOOL OWDryRun(void) {
    const char *e = getenv("OPENWINDOW_MENUBAR_DRY_RUN");
    return e && strcmp(e, "1") == 0;
}

static NSString *LoginDir(void) {
    const char *e = getenv("OPENWINDOW_MENUBAR_LOGIN_DIR");
    if (e && *e) return [NSString stringWithUTF8String:e];
    return [NSHomeDirectory() stringByAppendingPathComponent:@"Library/LaunchAgents"];
}

NSString *OWLoginItemPlistPath(void) {
    return [LoginDir() stringByAppendingPathComponent:[OWLoginItemLabel stringByAppendingString:@".plist"]];
}

NSDictionary *OWLoginItemPlist(NSString *exe) {
    return @{
        @"Label": OWLoginItemLabel,
        @"ProgramArguments": @[exe],
        @"RunAtLoad": @YES,
        @"KeepAlive": @NO,
        @"ProcessType": @"Interactive",
    };
}

static NSString *ExecutablePath(void) {
    char buf[4096];
    uint32_t n = sizeof buf;
    if (_NSGetExecutablePath(buf, &n) != 0) return NSProcessInfo.processInfo.arguments[0];
    char real[4096];
    return [NSString stringWithUTF8String:realpath(buf, real) ? real : buf];
}

NSString *OWLoginItemWritePlist(NSString *dir, NSString *exe, NSString **error) {
    NSError *e = nil;
    if (![NSFileManager.defaultManager createDirectoryAtPath:dir withIntermediateDirectories:YES attributes:nil error:&e]) {
        if (error) *error = [NSString stringWithFormat:@"cannot create %@: %@", dir, e.localizedDescription];
        return nil;
    }
    NSData *data = [NSPropertyListSerialization dataWithPropertyList:OWLoginItemPlist(exe) format:NSPropertyListXMLFormat_v1_0 options:0 error:&e];
    NSString *path = [dir stringByAppendingPathComponent:[OWLoginItemLabel stringByAppendingString:@".plist"]];
    if (!data || ![data writeToFile:path options:NSDataWritingAtomic error:&e]) {
        if (error) *error = [NSString stringWithFormat:@"cannot write %@: %@", path, e.localizedDescription];
        return nil;
    }
    return path;
}

BOOL OWLoginItemIsEnabled(void) {
    return [NSFileManager.defaultManager fileExistsAtPath:OWLoginItemPlistPath()];
}

static BOOL Launchctl(NSArray *args) {
    NSTask *t = [NSTask new];
    t.executableURL = [NSURL fileURLWithPath:@"/bin/launchctl"];
    t.arguments = args;
    t.standardOutput = NSFileHandle.fileHandleWithNullDevice;
    t.standardError = NSFileHandle.fileHandleWithNullDevice;
    if (![t launchAndReturnError:nil]) return NO;
    [t waitUntilExit];
    return t.terminationStatus == 0;
}

// When launchd started us from this very job, booting it out would kill the running helper.
static BOOL RunningUnderOwnJob(void) {
    const char *n = getenv("XPC_SERVICE_NAME");
    return n && strcmp(n, OWLoginItemLabel.UTF8String) == 0;
}

static NSString *Domain(void) { return [NSString stringWithFormat:@"gui/%u", getuid()]; }

static BOOL Apply(BOOL enabled, BOOL bootstrap, NSString **error) {
    NSString *path = OWLoginItemPlistPath();
    if (OWDryRun()) {
        gLastAction = enabled ? @"would_install" : @"would_remove";
        return YES;
    }
    if (enabled) {
        if (!OWLoginItemWritePlist(LoginDir(), ExecutablePath(), error)) return NO;
        gLastAction = @"installed";
        // bootstrap with RunAtLoad starts a second helper, which exits on the single-instance check.
        if (bootstrap && !getenv("OPENWINDOW_MENUBAR_LOGIN_DIR")) Launchctl(@[@"bootstrap", Domain(), path]);
        return YES;
    }
    if (bootstrap && !RunningUnderOwnJob() && !getenv("OPENWINDOW_MENUBAR_LOGIN_DIR"))
        Launchctl(@[@"bootout", [NSString stringWithFormat:@"%@/%@", Domain(), OWLoginItemLabel]]);
    NSError *e = nil;
    if ([NSFileManager.defaultManager fileExistsAtPath:path] && ![NSFileManager.defaultManager removeItemAtPath:path error:&e]) {
        if (error) *error = [NSString stringWithFormat:@"cannot remove %@: %@", path, e.localizedDescription];
        return NO;
    }
    gLastAction = @"removed";
    return YES;
}

BOOL OWLoginItemSetEnabled(BOOL enabled, NSString **error) { return Apply(enabled, YES, error); }

NSDictionary *OWLoginItemStatus(void) {
    return @{@"installed": @(OWLoginItemIsEnabled()), @"path": OWLoginItemPlistPath(),
             @"dry_run": @(OWDryRun()), @"last_action": gLastAction};
}

void OWLoginItemInstall(void) {
    // Startup reconcile: make the file match the setting, without touching launchd (we are running).
    BOOL want = OWSettingBool(@"launch_at_login");
    NSString *err = nil;
    if (want != OWLoginItemIsEnabled() || (OWDryRun() && want)) {
        if (!Apply(want, NO, &err)) fprintf(stderr, "openwindow-menubar: launch at login: %s\n", err.UTF8String);
    }
    static BOOL last;
    last = want;
    [NSNotificationCenter.defaultCenter addObserverForName:OWSettingsChangedNotification object:nil queue:nil
                                                usingBlock:^(NSNotification *n) {
        BOOL now = OWSettingBool(@"launch_at_login");
        if (now == last) return;
        NSString *e = nil;
        if (Apply(now, YES, &e)) last = now;
        else fprintf(stderr, "openwindow-menubar: launch at login: %s\n", e.UTF8String);
    }];
}
