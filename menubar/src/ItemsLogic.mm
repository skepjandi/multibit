#import "ItemsLogic.h"
#include <cmath>

BOOL OWDividerPresent(CGRect d) { return !(CGRectIsNull(d) || (d.size.width == 0 && d.size.height == 0)); }

int OWSideOfDivider(CGRect item, CGRect d) {
    CGFloat mid = CGRectGetMidX(item);
    if (mid >= CGRectGetMaxX(d)) return 1;
    if (mid < CGRectGetMinX(d)) return -1;
    return mid < CGRectGetMidX(d) ? -1 : 1;
}

OWSection OWClassifyFrame(CGRect item, CGRect hidden, CGRect alwaysHidden) {
    if (!OWDividerPresent(hidden)) return OWSectionVisible;
    if (OWSideOfDivider(item, hidden) > 0) return OWSectionVisible;
    if (OWDividerPresent(alwaysHidden) && OWSideOfDivider(item, alwaysHidden) < 0) return OWSectionAlwaysHidden;
    return OWSectionHidden;
}

NSString *OWMakeItemId(pid_t pid, CGWindowID windowID) {
    return [NSString stringWithFormat:@"%d:%u", pid, windowID];
}

BOOL OWParseItemId(NSString *itemId, pid_t *pid, CGWindowID *windowID) {
    NSArray<NSString *> *parts = [itemId componentsSeparatedByString:@":"];
    if (parts.count != 2) return NO;
    NSCharacterSet *notDigits = NSCharacterSet.decimalDigitCharacterSet.invertedSet;
    for (NSString *part in parts) {
        if (part.length == 0 || [part rangeOfCharacterFromSet:notDigits].location != NSNotFound) return NO;
    }
    NSScanner *a = [NSScanner scannerWithString:parts[0]], *b = [NSScanner scannerWithString:parts[1]];
    int p = 0;
    long long w = 0;
    if (![a scanInt:&p] || !a.atEnd || p <= 0) return NO;
    if (![b scanLongLong:&w] || !b.atEnd || w <= 0 || w > UINT32_MAX) return NO;
    if (pid) *pid = p;
    if (windowID) *windowID = (CGWindowID)w;
    return YES;
}

BOOL OWItemMatchesQuery(NSString *owner, NSString *title, NSString *bundleID, NSString *query) {
    NSString *q = [query stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    if (q.length == 0) return YES;
    NSStringCompareOptions o = NSCaseInsensitiveSearch | NSDiacriticInsensitiveSearch;
    for (NSString *field in @[owner ?: @"", title ?: @"", bundleID ?: @""]) {
        if ([field rangeOfString:q options:o].location != NSNotFound) return YES;
    }
    return NO;
}

BOOL OWItemIsMovable(NSString *bundleID, NSString *name) {
    if (![bundleID isEqualToString:@"com.apple.controlcenter"] &&
        ![bundleID isEqualToString:@"com.apple.notificationcenterui"]) return YES;
    if ([bundleID isEqualToString:@"com.apple.notificationcenterui"]) return NO;
    // Control Center hosts every system item; only the clock and the Control Center icon are pinned.
    NSString *n = name.lowercaseString ?: @"";
    return !([n isEqualToString:@"clock"] || [n hasPrefix:@"bentobox"] || [n hasPrefix:@"control cent"]);
}

static NSInteger BandDisplay(CGRect f, NSArray<NSValue *> *displays) {
    for (NSUInteger i = 0; i < displays.count; i++) {
        CGRect d = displays[i].rectValue;
        if (CGRectGetMinY(f) >= d.origin.y - 64 && CGRectGetMinY(f) <= d.origin.y + 8 &&
            CGRectGetMidX(f) >= CGRectGetMinX(d) && CGRectGetMidX(f) < CGRectGetMaxX(d)) return (NSInteger)i;
    }
    return -1;
}

BOOL OWLooksLikeStatusItem(CGRect f, BOOL own, NSString *name, NSArray<NSValue *> *displays) {
    if (f.size.height <= 0 || f.size.height > 64) return NO;
    if (own && f.size.width >= 400 && name.length == 0) return NO;
    for (NSValue *v in displays) {
        CGRect d = v.rectValue;
        if (CGRectGetMinY(f) >= d.origin.y - 64 && CGRectGetMinY(f) <= d.origin.y + 8) return YES;
    }
    return NO;
}

NSInteger OWDisplayIndexForFrame(CGRect f, NSArray<NSValue *> *displays) {
    NSInteger i = BandDisplay(f, displays);
    if (i >= 0 || displays.count == 0) return i;
    for (NSUInteger k = 0; k < displays.count; k++) {
        CGRect d = displays[k].rectValue;
        if (CGRectGetMinY(f) >= d.origin.y - 64 && CGRectGetMinY(f) <= d.origin.y + 8) return (NSInteger)k;
    }
    return 0;
}

BOOL OWFrameOnScreen(CGRect f, NSArray<NSValue *> *displays) {
    for (NSValue *v in displays) {
        CGRect d = v.rectValue;
        if (CGRectGetMidX(f) >= CGRectGetMinX(d) && CGRectGetMidX(f) < CGRectGetMaxX(d)) return YES;
    }
    return NO;
}

BOOL OWHiddenByNotch(CGRect item, CGRect display, CGFloat notchRightEdge) {
    if (std::isnan(notchRightEdge)) return NO;
    CGFloat mid = CGRectGetMidX(item);
    return mid >= CGRectGetMinX(display) && mid < CGRectGetMaxX(display) && mid < notchRightEdge;
}

BOOL OWAXFrameMatchesWindow(CGRect ax, CGRect w) {
    CGRect inflated = CGRectInset(w, -3, -3);
    return CGRectContainsPoint(inflated, CGPointMake(CGRectGetMidX(ax), CGRectGetMidY(ax)));
}

BOOL OWMoveTargetX(OWSection section, CGRect hidden, CGRect alwaysHidden, const CGRect *before, const CGRect *after,
                   CGFloat *outX, NSString **error) {
    static const CGFloat margin = 8;
    if (before) { *outX = CGRectGetMinX(*before) + 2; return YES; }
    if (after) { *outX = CGRectGetMaxX(*after) - 2; return YES; }
    switch (section) {
        case OWSectionVisible:
            if (!OWDividerPresent(hidden)) { *error = @"the hidden section is not available"; return NO; }
            *outX = CGRectGetMaxX(hidden) + margin;
            return YES;
        case OWSectionHidden:
            if (!OWDividerPresent(hidden)) { *error = @"the hidden section is not available"; return NO; }
            *outX = CGRectGetMinX(hidden) - margin;
            return YES;
        case OWSectionAlwaysHidden:
            if (!OWDividerPresent(alwaysHidden)) { *error = @"the always hidden section is not enabled"; return NO; }
            *outX = CGRectGetMinX(alwaysHidden) - margin;
            return YES;
    }
    *error = @"invalid section";
    return NO;
}
