#import <Cocoa/Cocoa.h>
#import "IceBar.h"
#import "Registry.h"
#import "Sections.h"
#import "Settings.h"

NSNotificationName const OWSectionsChangedNotification = @"OWSectionsChanged";

static const CGFloat kCollapsedLength = 10000;
static NSString *const kToggleName = @"openwindow.menubar.toggle";
static NSString *const kHiddenName = @"openwindow.menubar.hidden";
static NSString *const kAlwaysName = @"openwindow.menubar.always";

static NSStatusItem *gToggle, *gHidden, *gAlways;
static BOOL gHiddenExpanded, gAlwaysExpanded;
static NSString *gSignature;
static id gController;
static BOOL gSeededNow;   // first run after the layout was seeded: start expanded so nothing vanishes

NSString *OWSectionName(OWSection s) {
    switch (s) {
        case OWSectionVisible: return @"visible";
        case OWSectionHidden: return @"hidden";
        case OWSectionAlwaysHidden: return @"always_hidden";
    }
    return @"visible";
}

BOOL OWSectionFromName(NSString *name, OWSection *out) {
    for (NSInteger i = OWSectionVisible; i <= OWSectionAlwaysHidden; i++)
        if ([OWSectionName((OWSection)i) isEqualToString:name]) { if (out) *out = (OWSection)i; return YES; }
    return NO;
}

// ---- drawing ----------------------------------------------------------------------------

static NSImage *DrawIcon(NSSize size, BOOL (^draw)(void)) {
    NSImage *img = [NSImage imageWithSize:size flipped:NO drawingHandler:^BOOL(NSRect r) { return draw(); }];
    [img setTemplate:YES];
    return img;
}

static NSImage *ToggleIcon(NSString *kind, BOOL expanded) {
    return DrawIcon(NSMakeSize(18, 18), ^BOOL{
        [NSColor.blackColor set];
        if ([kind isEqualToString:@"dot"]) {
            NSBezierPath *p = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(5.5, 5.5, 7, 7)];
            if (expanded) { p = [NSBezierPath bezierPathWithOvalInRect:NSMakeRect(6.5, 6.5, 5, 5)]; p.lineWidth = 1.5; [p stroke]; }
            else [p fill];
        } else if ([kind isEqualToString:@"ellipsis"]) {
            CGFloat a = expanded ? 0.5 : 1.0;
            [[NSColor.blackColor colorWithAlphaComponent:a] set];
            for (int i = 0; i < 3; i++) [[NSBezierPath bezierPathWithOvalInRect:NSMakeRect(2.7 + i * 5, 7.2, 3.6, 3.6)] fill];
        } else if ([kind isEqualToString:@"logo"]) {
            // 2x2 tiles; the accented tile moves when the section is expanded.
            for (int i = 0; i < 4; i++) {
                int col = i % 2, row = i / 2;
                BOOL accent = expanded ? (i == 3) : (i == 0);
                [[NSColor.blackColor colorWithAlphaComponent:accent ? 1.0 : 0.4] set];
                NSRect t = NSMakeRect(3.5 + col * 6, 3.5 + row * 6, 5, 5);
                [[NSBezierPath bezierPathWithRoundedRect:t xRadius:1.3 yRadius:1.3] fill];
            }
        } else {   // chevron: points left (reveal leftwards) when collapsed
            NSBezierPath *p = [NSBezierPath bezierPath];
            CGFloat a = expanded ? 7 : 11, b = expanded ? 11 : 7;
            [p moveToPoint:NSMakePoint(a, 4)];
            [p lineToPoint:NSMakePoint(b, 9)];
            [p lineToPoint:NSMakePoint(a, 14)];
            p.lineWidth = 2; p.lineCapStyle = NSLineCapStyleRound; p.lineJoinStyle = NSLineJoinStyleRound;
            [p stroke];
        }
        return YES;
    });
}

static NSImage *DividerIcon(BOOL doubleBar) {
    return DrawIcon(NSMakeSize(10, 18), ^BOOL{
        [[NSColor.blackColor colorWithAlphaComponent:0.7] set];
        NSBezierPath *p = [NSBezierPath bezierPath];
        CGFloat xs[2] = {doubleBar ? 3.5 : 5, 6.5};
        for (int i = 0; i < (doubleBar ? 2 : 1); i++) { [p moveToPoint:NSMakePoint(xs[i], 3)]; [p lineToPoint:NSMakePoint(xs[i], 15)]; }
        p.lineWidth = 1.2; p.lineCapStyle = NSLineCapStyleRound;
        [p stroke];
        return YES;
    });
}

// ---- items ------------------------------------------------------------------------------

static BOOL ItemsActive(void) { return gToggle != nil; }

static CGRect GlobalFrame(NSStatusItem *item) {
    NSWindow *w = item.button.window;
    NSScreen *primary = NSScreen.screens.firstObject;
    if (!w || !primary) return CGRectZero;
    NSRect f = w.frame;
    return CGRectMake(f.origin.x, NSMaxY(primary.frame) - NSMaxY(f), f.size.width, f.size.height);
}

CGRect OWDividerFrame(OWSection d) {
    if (d == OWSectionHidden) return GlobalFrame(gHidden);
    if (d == OWSectionAlwaysHidden) return GlobalFrame(gAlways);
    return CGRectZero;
}

CGRect OWToggleItemFrame(void) { return GlobalFrame(gToggle); }

static void ApplyState(void) {
    BOOL icons = OWSettingBool(@"show_divider_icons");
    CGFloat shown = icons ? 12 : 3;
    gHidden.length = gHiddenExpanded ? shown : kCollapsedLength;
    gHidden.button.image = icons && gHiddenExpanded ? DividerIcon(NO) : nil;
    if (gAlways) {
        gAlways.length = gAlwaysExpanded ? shown : kCollapsedLength;
        gAlways.button.image = icons && gAlwaysExpanded ? DividerIcon(YES) : nil;
    }
    gToggle.button.image = ToggleIcon(OWSettingString(@"icon"), gHiddenExpanded);
}

static void Post(OWSection s, BOOL expanded) {
    [NSNotificationCenter.defaultCenter postNotificationName:OWSectionsChangedNotification object:nil
                                                    userInfo:@{@"section": OWSectionName(s), @"expanded": @(expanded)}];
}

BOOL OWSectionIsExpanded(OWSection s) {
    if (!ItemsActive() || s == OWSectionVisible) return YES;
    return s == OWSectionHidden ? gHiddenExpanded : (gAlways ? gAlwaysExpanded : YES);
}

void OWSetSectionExpanded(OWSection s, BOOL expanded, NSString *reason) {
    if (!ItemsActive() || s == OWSectionVisible) return;
    BOOL oldH = gHiddenExpanded, oldA = gAlwaysExpanded;
    if (s == OWSectionHidden) {
        gHiddenExpanded = expanded;
        if (!expanded) gAlwaysExpanded = NO;
    } else if (gAlways) {
        gAlwaysExpanded = expanded;
        if (expanded) gHiddenExpanded = YES;
    }
    if (oldH == gHiddenExpanded && oldA == gAlwaysExpanded) return;
    ApplyState();
    if (oldH != gHiddenExpanded) Post(OWSectionHidden, gHiddenExpanded);
    if (oldA != gAlwaysExpanded) Post(OWSectionAlwaysHidden, gAlwaysExpanded);
}

BOOL OWSectionIsRevealed(OWSection s) {
    return OWSettingBool(@"use_bar") ? OWBarIsVisible() : OWSectionIsExpanded(s);
}

void OWRevealSection(OWSection s, BOOL reveal, NSString *reason) {
    if (!OWSettingBool(@"use_bar")) { OWSetSectionExpanded(s, reveal, reason); return; }
    if (reveal) OWBarShow(s); else OWBarHide();
    Post(s, reveal);
}

// ---- menu / clicks ----------------------------------------------------------------------

@interface OWSectionsController : NSObject <NSMenuDelegate>
@end

static void ToggleSection(OWSection s, NSString *reason) {
    OWRevealSection(s, !OWSectionIsRevealed(s), reason);
}

@implementation OWSectionsController
- (void)clicked:(NSStatusBarButton *)sender {
    NSEvent *e = NSApp.currentEvent;
    BOOL right = e.type == NSEventTypeRightMouseUp || (e.modifierFlags & NSEventModifierFlagControl);
    if (right) { [self showMenu]; return; }
    BOOL option = e.modifierFlags & NSEventModifierFlagOption;
    ToggleSection(option && gAlways ? OWSectionAlwaysHidden : OWSectionHidden, @"toggle click");
}

- (void)showMenu {
    NSMenu *m = [NSMenu new];
    m.delegate = self;
    NSMenuItem *h = [m addItemWithTitle:OWSectionIsRevealed(OWSectionHidden) ? @"Hide Hidden Items" : @"Show Hidden Items"
                                 action:@selector(menuToggleHidden:) keyEquivalent:@""];
    h.target = self;
    if (gAlways) {
        NSMenuItem *a = [m addItemWithTitle:OWSectionIsRevealed(OWSectionAlwaysHidden) ? @"Hide Always-Hidden Items" : @"Show Always-Hidden Items"
                                     action:@selector(menuToggleAlways:) keyEquivalent:@""];
        a.target = self;
    }
    [m addItem:NSMenuItem.separatorItem];
    [m addItemWithTitle:@"Settings: OpenWindow app > Menu Bar (or `openwindow menubar`)" action:nil keyEquivalent:@""].enabled = NO;
    [m addItem:NSMenuItem.separatorItem];
    NSMenuItem *q = [m addItemWithTitle:@"Quit Menu Bar Helper" action:@selector(menuQuit:) keyEquivalent:@""];
    q.target = self;
    gToggle.menu = m;
    [gToggle.button performClick:nil];
}

- (void)menuDidClose:(NSMenu *)menu { gToggle.menu = nil; }
- (void)menuToggleHidden:(id)s { ToggleSection(OWSectionHidden, @"menu"); }
- (void)menuToggleAlways:(id)s { ToggleSection(OWSectionAlwaysHidden, @"menu"); }
- (void)menuQuit:(id)s { [NSApp terminate:nil]; }
@end

// ---- first-run layout ---------------------------------------------------------------------

// macOS stores a status item's position as its distance from the screen's right edge and orders
// items by that number. A new item with no stored position lands at the far LEFT, so the dividers
// would sit left of every other item and hide nothing. Seed them just left of the system items
// (Control Centre, clock, ...) and just right of every third-party item instead: then everything
// else is left of the divider and is hidden when the section collapses, which is the whole point.
// Done once (versioned), before any item is created. Skipped under test isolation so tests never
// touch the real defaults.
static NSString *const kSeedKey = @"OWPositionsSeededV1";
static NSString *const kPosPrefix = @"NSStatusItem Preferred Position ";

static double MaxSystemPosition(void) {
    double best = 0;
    CFArrayRef keys = CFPreferencesCopyKeyList(CFSTR("com.apple.controlcenter"), kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
    for (NSString *k in (__bridge NSArray *)keys) {
        if (![k hasPrefix:kPosPrefix]) continue;
        id v = CFBridgingRelease(CFPreferencesCopyValue((__bridge CFStringRef)k, CFSTR("com.apple.controlcenter"), kCFPreferencesCurrentUser, kCFPreferencesAnyHost));
        // Values far beyond the bar are stale "park it left" markers, not real positions.
        if ([v isKindOfClass:NSNumber.class] && [v doubleValue] < 1000) best = MAX(best, [v doubleValue]);
    }
    if (keys) CFRelease(keys);
    return best > 0 ? best : 274;
}

static void SeedPositions(void) {
    if (getenv("OPENWINDOW_MENUBAR_DATA_DIR")) return;
    NSUserDefaults *d = NSUserDefaults.standardUserDefaults;
    if ([d integerForKey:kSeedKey] >= 1) return;
    double base = MaxSystemPosition();
    NSDictionary *pos = @{kToggleName: @(base + 6), kHiddenName: @(base + 12), kAlwaysName: @(base + 18)};
    for (NSString *name in pos) [d setObject:pos[name] forKey:[kPosPrefix stringByAppendingString:name]];
    [d setInteger:1 forKey:kSeedKey];
    [d synchronize];
    // OpenWindow's own tray icon goes just right of the toggle so it is never hidden. The app reads
    // this when it next creates its tray icon.
    CFPreferencesSetValue(CFSTR("NSStatusItem Preferred Position Item-0"), (__bridge CFNumberRef)@(base + 2),
                          CFSTR("io.github.skepjandi.openwindow"), kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
    CFPreferencesSynchronize(CFSTR("io.github.skepjandi.openwindow"), kCFPreferencesCurrentUser, kCFPreferencesAnyHost);
    gSeededNow = YES;
}

// ---- reconcile --------------------------------------------------------------------------

static NSStatusItem *MakeItem(NSString *autosave) {
    NSStatusItem *it = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
    it.autosaveName = autosave;
    // A user who Cmd-dragged an item out of the bar leaves Visible=NO behind; that must not
    // silently disable the manager.
    it.visible = YES;
    it.button.imagePosition = NSImageOnly;
    return it;
}

static void RemoveItems(void) {
    for (NSStatusItem *it in @[gToggle ?: NSNull.null, gHidden ?: NSNull.null, gAlways ?: NSNull.null])
        if ([it isKindOfClass:NSStatusItem.class]) [NSStatusBar.systemStatusBar removeStatusItem:it];
    gToggle = gHidden = gAlways = nil;
}

static void Reconcile(void) {
    BOOL enabled = OWSettingBool(@"enabled"), always = OWSettingBool(@"always_hidden_enabled");
    NSString *sig = [NSString stringWithFormat:@"%d|%d|%@|%d|%d", enabled, always, OWSettingString(@"icon"),
                     OWSettingBool(@"show_divider_icons"), OWSettingBool(@"use_bar")];
    if ([sig isEqualToString:gSignature]) return;
    gSignature = sig;
    BOOL oldH = OWSectionIsExpanded(OWSectionHidden), oldA = OWSectionIsExpanded(OWSectionAlwaysHidden);

    if (!enabled) {
        RemoveItems();
        gHiddenExpanded = gAlwaysExpanded = NO;
    } else {
        if (!gToggle) {
            // Creation order matters: macOS places each new item to the left of the previous one.
            gToggle = MakeItem(kToggleName);
            gToggle.button.target = gController;
            gToggle.button.action = @selector(clicked:);
            [gToggle.button sendActionOn:NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp];
            gHidden = MakeItem(kHiddenName);
            gHiddenExpanded = gSeededNow;   // first run: show everything until the user collapses
            gAlwaysExpanded = NO;
        }
        if (always && !gAlways) gAlways = MakeItem(kAlwaysName);
        if (!always && gAlways) {
            [NSStatusBar.systemStatusBar removeStatusItem:gAlways];
            gAlways = nil;
            gAlwaysExpanded = NO;
        }
        // The bar replaces in-place expansion: items must stay collapsed so the bar can show them.
        if (OWSettingBool(@"use_bar")) gHiddenExpanded = gAlwaysExpanded = NO;
        ApplyState();
    }
    if (oldH != OWSectionIsExpanded(OWSectionHidden)) Post(OWSectionHidden, OWSectionIsExpanded(OWSectionHidden));
    if (oldA != OWSectionIsExpanded(OWSectionAlwaysHidden)) Post(OWSectionAlwaysHidden, OWSectionIsExpanded(OWSectionAlwaysHidden));
}

void OWSectionsShutdown(void) {
    if (gHidden) gHidden.length = 12;
    if (gAlways) gAlways.length = 12;
    RemoveItems();
}

// ---- protocol ---------------------------------------------------------------------------

static BOOL ParseSection(NSDictionary *params, OWSection *out, NSString **error) {
    NSString *name = params[@"section"] ?: @"hidden";
    if (![name isKindOfClass:NSString.class] || !OWSectionFromName(name, out)) {
        *error = [NSString stringWithFormat:@"invalid section: %@ (expected visible, hidden or always_hidden)", name];
        return NO;
    }
    if (*out == OWSectionVisible) { *error = @"the visible section cannot be shown or hidden"; return NO; }
    if (!OWSettingBool(@"enabled")) { *error = @"menu bar manager is disabled (settings.enabled is false)"; return NO; }
    if (*out == OWSectionAlwaysHidden && !OWSettingBool(@"always_hidden_enabled")) {
        *error = @"the always-hidden section is disabled (settings.always_hidden_enabled is false)";
        return NO;
    }
    return YES;
}

static void RegisterShowHide(NSString *method, int mode) {   // 0 show, 1 hide, 2 toggle
    OWRegister(method, ^id(NSDictionary *params, NSString **error) {
        OWSection s;
        if (!ParseSection(params, &s, error)) return nil;
        BOOL target = mode == 2 ? !OWSectionIsRevealed(s) : mode == 0;
        OWRevealSection(s, target, method);
        return @{@"expanded": @(OWSectionIsRevealed(s))};
    });
}

void OWSectionsInstall(void) {
    SeedPositions();
    gController = [OWSectionsController new];
    RegisterShowHide(@"menubar.show", 0);
    RegisterShowHide(@"menubar.hide", 1);
    RegisterShowHide(@"menubar.toggle", 2);
    OWRegister(@"menubar.divider_icons.toggle", ^id(NSDictionary *params, NSString **error) {
        BOOL next = !OWSettingBool(@"show_divider_icons");
        if (!OWSettingsSet(@{@"show_divider_icons": @(next)}, error)) return nil;
        return @{@"visible": @(next)};
    });

    [NSNotificationCenter.defaultCenter addObserverForName:OWSettingsChangedNotification object:nil queue:nil
                                                usingBlock:^(NSNotification *n) {
        Reconcile();
        if (ItemsActive()) ApplyState();   // icon/divider-icon edits that keep the signature stable
    }];
    // Displays coming and going can reset item windows; re-assert our lengths shortly after.
    void (^reassert)(NSNotification *) = ^(NSNotification *n) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 500 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
            if (ItemsActive()) ApplyState();
        });
    };
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationDidChangeScreenParametersNotification object:nil queue:nil usingBlock:reassert];
    [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceDidWakeNotification object:nil queue:nil usingBlock:reassert];
    [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceActiveSpaceDidChangeNotification object:nil queue:nil usingBlock:reassert];
    Reconcile();
}
