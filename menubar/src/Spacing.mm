#import <Cocoa/Cocoa.h>
#import "Items.h"
#import "LoginItem.h"
#import "Registry.h"
#import "Settings.h"
#import "Spacing.h"

static NSString *const kSpacingKey = @"NSStatusItemSpacing";
static NSString *const kPaddingKey = @"NSStatusItemSelectionPadding";

static NSString *ValidateOne(NSString *name, id v) {
    if (![v isKindOfClass:NSNumber.class] || CFGetTypeID((__bridge CFTypeRef)v) == CFBooleanGetTypeID())
        return [NSString stringWithFormat:@"%@ must be an integer between 0 and 16", name];
    double d = [v doubleValue];
    if (d != floor(d) || d < 0 || d > 16)
        return [NSString stringWithFormat:@"%@ must be an integer between 0 and 16", name];
    return nil;
}

NSString *OWSpacingValidate(id spacing, id padding) {
    return ValidateOne(@"spacing", spacing) ?: ValidateOne(@"padding", padding);
}

BOOL OWSpacingShouldSkip(NSString *bundleID, NSString *bundlePath, BOOL isSelf) {
    if (isSelf || bundlePath.length == 0 || bundleID.length == 0) return YES;
    if ([bundleID hasPrefix:@"com.apple."]) return YES;
    for (NSString *p in @[@"/System/", @"/usr/", @"/bin/", @"/sbin/"])
        if ([bundlePath hasPrefix:p]) return YES;
    return NO;
}

static void SetGlobal(NSString *key, NSNumber *value) {
    CFPreferencesSetValue((__bridge CFStringRef)key, (__bridge CFPropertyListRef)value, kCFPreferencesAnyApplication,
                          kCFPreferencesCurrentUser, kCFPreferencesCurrentHost);
    if (!value)   // reset: also clear a value written to the host-independent domain
        CFPreferencesSetValue((__bridge CFStringRef)key, NULL, kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
}

static void SpinRunLoop(NSTimeInterval s) {
    [NSRunLoop.currentRunLoop runUntilDate:[NSDate dateWithTimeIntervalSinceNow:s]];
}

// Apps that currently own a status item, split into relaunchable and skipped.
static void Classify(NSMutableArray<NSRunningApplication *> *restart, NSMutableArray<NSString *> *skipped) {
    NSMutableSet *seen = [NSMutableSet set];
    for (OWMenuBarItem *it in OWListMenuBarItems(NO)) {
        if (it.own || [seen containsObject:@(it.pid)]) continue;
        [seen addObject:@(it.pid)];
        NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:it.pid];
        NSString *name = app.localizedName ?: it.owner ?: [NSString stringWithFormat:@"pid %d", it.pid];
        BOOL policyOK = app && app.activationPolicy != NSApplicationActivationPolicyProhibited;
        if (!policyOK || OWSpacingShouldSkip(app.bundleIdentifier, app.bundleURL.path, app.processIdentifier == getpid())) {
            [skipped addObject:name];
        } else {
            [restart addObject:app];
        }
    }
}

static NSDictionary *Relaunch(NSArray<NSRunningApplication *> *apps, NSMutableArray<NSString *> *skipped, NSMutableArray<NSString *> *restarted) {
    NSMutableArray<NSURL *> *urls = [NSMutableArray array];
    for (NSRunningApplication *a in apps) { [urls addObject:a.bundleURL]; [a terminate]; }
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:6];
    for (NSRunningApplication *a in apps)
        while (!a.terminated && deadline.timeIntervalSinceNow > 0) SpinRunLoop(0.1);
    for (NSUInteger i = 0; i < apps.count; i++) {
        NSString *name = apps[i].localizedName ?: urls[i].lastPathComponent;
        if (!apps[i].terminated) { [skipped addObject:name]; continue; }
        NSWorkspaceOpenConfiguration *cfg = [NSWorkspaceOpenConfiguration configuration];
        cfg.activates = NO;
        __block BOOL done = NO, ok = NO;
        [NSWorkspace.sharedWorkspace openApplicationAtURL:urls[i] configuration:cfg completionHandler:^(NSRunningApplication *r, NSError *e) { ok = r != nil; done = YES; }];
        NSDate *d = [NSDate dateWithTimeIntervalSinceNow:8];
        while (!done && d.timeIntervalSinceNow > 0) SpinRunLoop(0.1);
        [(ok ? restarted : skipped) addObject:name];
    }
    return nil;
}

static NSDictionary *Perform(NSNumber *spacing, NSNumber *padding, BOOL requestedDry) {   // nil values = reset
    BOOL dry = requestedDry || OWDryRun();
    NSMutableArray<NSRunningApplication *> *apps = [NSMutableArray array];
    NSMutableArray<NSString *> *skipped = [NSMutableArray array], *restarted = [NSMutableArray array];
    Classify(apps, skipped);
    if (dry) {
        for (NSRunningApplication *a in apps) [restarted addObject:a.localizedName ?: a.bundleURL.lastPathComponent];
    } else {
        SetGlobal(kSpacingKey, spacing);
        SetGlobal(kPaddingKey, padding);
        CFPreferencesSynchronize(kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesCurrentHost);
        Relaunch(apps, skipped, restarted);
    }
    NSMutableDictionary *r = [@{@"applied": @YES, @"restart_required": @YES, @"restarted": restarted, @"skipped": skipped,
                                @"spacing": spacing ?: NSNull.null, @"padding": padding ?: NSNull.null} mutableCopy];
    if (dry) {
        r[@"dry_run"] = @YES;
        r[@"would_write"] = spacing ? @{kSpacingKey: spacing, kPaddingKey: padding} : @{@"delete": @[kSpacingKey, kPaddingKey]};
    }
    return r;
}

void OWSpacingInstall(void) {
    OWRegister(@"menubar.spacing.apply", ^id(NSDictionary *params, NSString **error) {
        id s = params[@"spacing"] ?: @(OWSettingNumber(@"spacing.spacing"));
        id p = params[@"padding"] ?: @(OWSettingNumber(@"spacing.padding"));
        NSString *bad = OWSpacingValidate(s, p);
        if (bad) { *error = bad; return nil; }
        return Perform(s, p, [params[@"dry_run"] boolValue]);
    });
    OWRegister(@"menubar.spacing.reset", ^id(NSDictionary *params, NSString **error) { return Perform(nil, nil, [params[@"dry_run"] boolValue]); });
}
