#import <Cocoa/Cocoa.h>
#import "Registry.h"
#import "Settings.h"

NSNotificationName const OWSettingsChangedNotification = @"OWSettingsChanged";

static NSDictionary *gSettings;
static NSString *gLoadError;
static NSObject *Lock(void) {
    static NSObject *l;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ l = [NSObject new]; });
    return l;
}

NSDictionary *OWSettingsDefaults(void) {
    return @{
        @"enabled": @YES,
        @"show_on_hover": @NO,
        @"hover_delay_ms": @200,
        @"show_on_click": @YES,
        @"show_on_scroll": @NO,
        @"auto_rehide": @YES,
        @"rehide_strategy": @"timed",
        @"rehide_after_secs": @15,
        @"hide_app_menus": @YES,
        @"always_hidden_enabled": @NO,
        @"use_bar": @NO,
        @"bar_location": @"dynamic",
        @"icon": @"chevron",
        @"show_divider_icons": @YES,
        @"spacing": @{@"enabled": @NO, @"spacing": @6, @"padding": @6},
        @"appearance": @{
            @"tint": @{@"mode": @"none", @"color": @"#007AFF66", @"color2": @"#AF52DE66"},
            @"shadow": @NO,
            @"border": @{@"enabled": @NO, @"color": @"#FFFFFF40", @"width": @1.0},
            @"shape": @{@"mode": @"none", @"end_caps": @"round", @"leading_margin": @0, @"trailing_margin": @0},
        },
        @"launch_at_login": @NO,
    };
}

// path -> allowed values / numeric range / colour flag.
static NSDictionary *Constraints(void) {
    static NSDictionary *c;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        c = @{
            @"rehide_strategy": @{@"enum": @[@"timed", @"focus_change", @"smart"]},
            @"bar_location": @{@"enum": @[@"dynamic", @"mouse", @"icon"]},
            @"icon": @{@"enum": @[@"chevron", @"dot", @"ellipsis", @"logo"]},
            @"appearance.tint.mode": @{@"enum": @[@"none", @"solid", @"gradient"]},
            @"appearance.shape.mode": @{@"enum": @[@"none", @"full", @"split"]},
            @"appearance.shape.end_caps": @{@"enum": @[@"round", @"square"]},
            @"hover_delay_ms": @{@"min": @0, @"max": @5000, @"int": @YES},
            @"rehide_after_secs": @{@"min": @1, @"max": @3600, @"int": @YES},
            @"spacing.spacing": @{@"min": @0, @"max": @16, @"int": @YES},
            @"spacing.padding": @{@"min": @0, @"max": @16, @"int": @YES},
            @"appearance.border.width": @{@"min": @0, @"max": @20},
            @"appearance.shape.leading_margin": @{@"min": @0, @"max": @200},
            @"appearance.shape.trailing_margin": @{@"min": @0, @"max": @200},
            @"appearance.tint.color": @{@"color": @YES},
            @"appearance.tint.color2": @{@"color": @YES},
            @"appearance.border.color": @{@"color": @YES},
        };
    });
    return c;
}

static BOOL IsBool(id v) {
    return [v isKindOfClass:NSNumber.class] && CFGetTypeID((__bridge CFTypeRef)v) == CFBooleanGetTypeID();
}

BOOL OWParseColor(NSString *hex, double rgba[4]) {
    if (hex.length != 7 && hex.length != 9) return NO;
    if ([hex characterAtIndex:0] != '#') return NO;
    unsigned v[4] = {0, 0, 0, 255};
    for (NSUInteger i = 0; i < (hex.length - 1) / 2; i++) {
        NSString *pair = [hex substringWithRange:NSMakeRange(1 + i * 2, 2)];
        NSScanner *sc = [NSScanner scannerWithString:pair];
        unsigned x;
        if (![sc scanHexInt:&x] || !sc.atEnd) return NO;
        // scanHexInt accepts "0x" prefixes and signs only past two chars; length 2 keeps it strict
        for (NSUInteger k = 0; k < 2; k++)
            if (!isxdigit([pair characterAtIndex:k])) return NO;
        v[i] = x;
    }
    for (int i = 0; i < 4; i++) rgba[i] = v[i] / 255.0;
    return YES;
}

NSColor *OWColorSetting(NSString *path) {
    double c[4];
    if (!OWParseColor(OWSettingString(path), c)) return NSColor.clearColor;
    return [NSColor colorWithSRGBRed:c[0] green:c[1] blue:c[2] alpha:c[3]];
}

static id ValidateLeaf(NSString *path, id cur, id v, NSString **err) {
    NSDictionary *rule = Constraints()[path];
    if (IsBool(cur)) {
        if (!IsBool(v)) { *err = [NSString stringWithFormat:@"invalid value for %@: expected true or false", path]; return nil; }
        return v;
    }
    if ([cur isKindOfClass:NSNumber.class]) {
        if (![v isKindOfClass:NSNumber.class] || IsBool(v)) {
            *err = [NSString stringWithFormat:@"invalid value for %@: expected a number", path];
            return nil;
        }
        double x = [v doubleValue];
        if (isnan(x) || isinf(x)) { *err = [NSString stringWithFormat:@"invalid value for %@: not a finite number", path]; return nil; }
        if (rule[@"min"]) x = MAX(x, [rule[@"min"] doubleValue]);
        if (rule[@"max"]) x = MIN(x, [rule[@"max"] doubleValue]);
        if ([rule[@"int"] boolValue]) return @((long long)llround(x));
        return @(x);
    }
    if (![v isKindOfClass:NSString.class]) {
        *err = [NSString stringWithFormat:@"invalid value for %@: expected a string", path];
        return nil;
    }
    NSArray *allowed = rule[@"enum"];
    if (allowed && ![allowed containsObject:v]) {
        *err = [NSString stringWithFormat:@"invalid value for %@: expected one of %@", path, [allowed componentsJoinedByString:@", "]];
        return nil;
    }
    if ([rule[@"color"] boolValue]) {
        double c[4];
        if (!OWParseColor(v, c)) {
            *err = [NSString stringWithFormat:@"invalid value for %@: expected #RRGGBB or #RRGGBBAA", path];
            return nil;
        }
        return [v uppercaseString];
    }
    return v;
}

static NSDictionary *MergeLevel(NSDictionary *base, NSDictionary *patch, NSString *prefix, NSString **err) {
    NSMutableDictionary *out = [base mutableCopy];
    for (NSString *key in [patch.allKeys sortedArrayUsingSelector:@selector(compare:)]) {
        NSString *path = prefix.length ? [NSString stringWithFormat:@"%@.%@", prefix, key] : key;
        id cur = base[key];
        id v = patch[key];
        if (!cur) { *err = [NSString stringWithFormat:@"unknown setting: %@", path]; return nil; }
        if ([cur isKindOfClass:NSDictionary.class]) {
            if (![v isKindOfClass:NSDictionary.class]) {
                *err = [NSString stringWithFormat:@"invalid value for %@: expected an object", path];
                return nil;
            }
            NSDictionary *sub = MergeLevel(cur, v, path, err);
            if (!sub) return nil;
            out[key] = sub;
        } else {
            id n = ValidateLeaf(path, cur, v, err);
            if (!n) return nil;
            out[key] = n;
        }
    }
    return out;
}

NSDictionary *OWSettingsMerge(NSDictionary *base, NSDictionary *patch, NSString **error) {
    NSString *err = nil;
    NSDictionary *r = MergeLevel(base, patch, @"", &err);
    if (!r && error) *error = err;
    return r;
}

NSDictionary *OWSettingsCurrent(void) {
    @synchronized(Lock()) { return gSettings ?: OWSettingsDefaults(); }
}

static id Lookup(NSString *path) {
    id cur = OWSettingsCurrent();
    for (NSString *k in [path componentsSeparatedByString:@"."]) {
        if (![cur isKindOfClass:NSDictionary.class]) return nil;
        cur = cur[k];
    }
    return cur;
}

BOOL OWSettingBool(NSString *path) { return [Lookup(path) boolValue]; }
double OWSettingNumber(NSString *path) { return [Lookup(path) doubleValue]; }
NSString *OWSettingString(NSString *path) {
    id v = Lookup(path);
    return [v isKindOfClass:NSString.class] ? v : @"";
}

NSString *OWSettingsLoadError(void) { return gLoadError; }

NSString *OWSettingsDataDir(void) {
    const char *env = getenv("OPENWINDOW_MENUBAR_DATA_DIR");
    if (env && *env) return [NSString stringWithUTF8String:env];
    return [NSHomeDirectory() stringByAppendingPathComponent:@"Library/Application Support/openwindow"];
}

static NSString *FilePath(void) { return [OWSettingsDataDir() stringByAppendingPathComponent:@"menubar.json"]; }

static BOOL Save(NSDictionary *s, NSString **error) {
    NSError *e = nil;
    if (![NSFileManager.defaultManager createDirectoryAtPath:OWSettingsDataDir() withIntermediateDirectories:YES
                                                  attributes:@{NSFilePosixPermissions: @0700} error:&e]) {
        if (error) *error = [NSString stringWithFormat:@"cannot create %@: %@", OWSettingsDataDir(), e.localizedDescription];
        return NO;
    }
    NSData *data = [NSJSONSerialization dataWithJSONObject:s
                                                   options:NSJSONWritingPrettyPrinted | NSJSONWritingSortedKeys | NSJSONWritingWithoutEscapingSlashes
                                                     error:&e];
    if (!data || ![data writeToFile:FilePath() options:NSDataWritingAtomic error:&e]) {
        if (error) *error = [NSString stringWithFormat:@"cannot write %@: %@", FilePath(), e.localizedDescription];
        return NO;
    }
    return YES;
}

BOOL OWSettingsSet(NSDictionary *patch, NSString **error) {
    NSDictionary *old = OWSettingsCurrent();
    NSDictionary *merged = OWSettingsMerge(old, patch, error);
    if (!merged) return NO;
    if ([merged isEqualToDictionary:old]) return YES;
    if (!Save(merged, error)) return NO;
    @synchronized(Lock()) { gSettings = merged; }
    [NSNotificationCenter.defaultCenter postNotificationName:OWSettingsChangedNotification object:nil];
    return YES;
}

// Corrupt or unusable files are moved aside so the next save does not destroy the evidence.
static void Load(void) {
    NSString *path = FilePath();
    NSData *data = [NSData dataWithContentsOfFile:path];
    NSDictionary *loaded = nil;
    if (!data) { gSettings = OWSettingsDefaults(); return; }
    NSError *e = nil;
    id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:&e];
    NSString *err = nil;
    if (!obj) err = [NSString stringWithFormat:@"%@ is not valid JSON: %@", path, e.localizedDescription];
    else if (![obj isKindOfClass:NSDictionary.class]) err = [NSString stringWithFormat:@"%@ must contain a JSON object", path];
    else {
        NSString *mergeErr = nil;
        loaded = OWSettingsMerge(OWSettingsDefaults(), obj, &mergeErr);
        if (!loaded) err = [NSString stringWithFormat:@"%@: %@", path, mergeErr];
    }
    if (loaded) { gSettings = loaded; return; }
    gLoadError = [err stringByAppendingString:@" (using defaults; file kept as menubar.json.corrupt)"];
    NSString *aside = [path stringByAppendingString:@".corrupt"];
    [NSFileManager.defaultManager removeItemAtPath:aside error:nil];
    [NSFileManager.defaultManager moveItemAtPath:path toPath:aside error:nil];
    gSettings = OWSettingsDefaults();
    fprintf(stderr, "openwindow-menubar: %s\n", gLoadError.UTF8String);
}

void OWSettingsInstall(void) {
    Load();
    OWRegister(@"menubar.settings.get", ^id(NSDictionary *params, NSString **error) { return OWSettingsCurrent(); });
    OWRegister(@"menubar.settings.set", ^id(NSDictionary *params, NSString **error) {
        if (!OWSettingsSet(params, error)) return nil;
        return OWSettingsCurrent();
    });
}
