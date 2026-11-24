#import <Cocoa/Cocoa.h>
#import "SearchPanel.h"
#import "Items.h"
#import "Registry.h"

// Spotlight-style panel listing every menu bar item; typing filters, Return clicks the selection.
// Look follows ui/DESIGN.md: graphite surface, one amber accent, mono letter-spaced captions.

static const CGFloat kWidth = 640, kFieldH = 52, kRowH = 44, kMaxRows = 8;

static NSColor *hex(uint32_t rgb, CGFloat a) {
    return [NSColor colorWithSRGBRed:((rgb >> 16) & 255) / 255.0 green:((rgb >> 8) & 255) / 255.0
                                blue:(rgb & 255) / 255.0 alpha:a];
}
static NSColor *amber(void) { return hex(0xffb224, 1); }
static NSColor *warmWhite(void) { return hex(0xf2ede4, 1); }
static NSColor *dimText(void) { return hex(0xf2ede4, 0.55); }

static NSFont *monoFont(CGFloat size) {
    NSFont *f = [NSFont fontWithName:@"IBMPlexMono" size:size];
    return f ?: [NSFont monospacedSystemFontOfSize:size weight:NSFontWeightRegular];
}
static NSFont *sansFont(CGFloat size, NSFontWeight w) {
    NSFont *f = [NSFont fontWithName:@"IBMPlexSans" size:size];
    return f ?: [NSFont systemFontOfSize:size weight:w];
}

static NSString *sectionTag(OWSection s) {
    switch (s) {
        case OWSectionVisible: return @"VISIBLE";
        case OWSectionHidden: return @"HIDDEN";
        case OWSectionAlwaysHidden: return @"ALWAYS HIDDEN";
    }
    return @"";
}

#pragma mark - Row

@interface OWSearchRowView : NSTableRowView @end
@implementation OWSearchRowView
- (void)drawSelectionInRect:(NSRect)r {
    NSRect b = NSInsetRect(self.bounds, 6, 1);
    [hex(0xffb224, 0.12) setFill];
    [[NSBezierPath bezierPathWithRoundedRect:b xRadius:4 yRadius:4] fill];
    [amber() setFill];
    NSRectFill(NSMakeRect(b.origin.x, b.origin.y + 6, 2, b.size.height - 12));
}
@end

@interface OWSearchCell : NSView
- (void)configureWithItem:(OWMenuBarItem *)item image:(nullable NSImage *)image;
@end
@implementation OWSearchCell {
    NSImageView *_icon;
    NSTextField *_title, *_owner, *_tag;
}
- (instancetype)initWithFrame:(NSRect)f {
    if ((self = [super initWithFrame:f])) {
        _icon = [NSImageView new];
        _icon.imageScaling = NSImageScaleProportionallyDown;
        _title = [NSTextField labelWithString:@""];
        _title.font = sansFont(13, NSFontWeightMedium);
        _title.textColor = warmWhite();
        _title.lineBreakMode = NSLineBreakByTruncatingTail;
        _owner = [NSTextField labelWithString:@""];
        _owner.font = sansFont(11, NSFontWeightRegular);
        _owner.textColor = dimText();
        _owner.lineBreakMode = NSLineBreakByTruncatingTail;
        _tag = [NSTextField labelWithString:@""];
        _tag.alignment = NSTextAlignmentRight;
        for (NSView *v in @[_icon, _title, _owner, _tag]) [self addSubview:v];
    }
    return self;
}
- (void)configureWithItem:(OWMenuBarItem *)it image:(NSImage *)image {
    NSRunningApplication *app = [NSRunningApplication runningApplicationWithProcessIdentifier:it.pid];
    _icon.image = image ?: app.icon;
    _title.stringValue = it.title.length ? it.title : it.owner;
    _owner.stringValue = it.title.length ? it.owner : (it.bundleID ?: @"");
    _tag.attributedStringValue = [[NSAttributedString alloc] initWithString:sectionTag(it.section) attributes:@{
        NSFontAttributeName: monoFont(9.5), NSForegroundColorAttributeName: hex(0xf2ede4, 0.4),
        NSKernAttributeName: @1.2}];
    [self setNeedsLayout:YES];
}
- (void)layout {
    [super layout];
    NSRect b = self.bounds;
    _icon.frame = NSMakeRect(16, (b.size.height - 24) / 2, 36, 24);
    CGFloat tagW = 92;
    _tag.frame = NSMakeRect(b.size.width - tagW - 16, (b.size.height - 14) / 2, tagW, 14);
    CGFloat x = 64, w = b.size.width - x - tagW - 24;
    _title.frame = NSMakeRect(x, b.size.height / 2 - 1, w, 17);
    _owner.frame = NSMakeRect(x, b.size.height / 2 - 16, w, 14);
}
@end

#pragma mark - Panel

@interface OWSearchPanel : NSPanel
@property (nonatomic, copy) void (^onKey)(NSEvent *e, BOOL *handled);
@end
@implementation OWSearchPanel
- (BOOL)canBecomeKeyWindow { return YES; }
- (BOOL)canBecomeMainWindow { return NO; }
- (void)route:(NSEvent *)e handled:(BOOL *)h { if (self.onKey) self.onKey(e, h); }
- (void)sendEvent:(NSEvent *)e {
    BOOL handled = NO;
    if (e.type == NSEventTypeKeyDown) [self route:e handled:&handled];
    if (!handled) [super sendEvent:e];
}
- (BOOL)performKeyEquivalent:(NSEvent *)e {
    BOOL handled = NO;
    if (e.type == NSEventTypeKeyDown) [self route:e handled:&handled];
    return handled ?: [super performKeyEquivalent:e];
}
@end

#pragma mark - Controller

@interface OWSearchController : NSObject <NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate>
+ (instancetype)shared;
- (void)show;
- (void)hide;
- (BOOL)visible;
- (void)setQuery:(NSString *)q;
- (NSArray<OWMenuBarItem *> *)results;
- (void)selectRow:(NSInteger)i;
- (void)activateSelectionRight:(BOOL)right;
- (NSPanel *)panel;
- (BOOL)handleKey:(NSEvent *)e;
@end

@implementation OWSearchController {
    OWSearchPanel *_panel;
    NSTextField *_field;
    NSTableView *_table;
    NSScrollView *_scroll;
    NSTextField *_empty;
    NSArray<OWMenuBarItem *> *_all, *_results;
    NSMutableDictionary<NSString *, NSImage *> *_images;
    BOOL _visible;
}

+ (instancetype)shared {
    static OWSearchController *c; static dispatch_once_t once;
    dispatch_once(&once, ^{ c = [OWSearchController new]; });
    return c;
}
- (BOOL)visible { return _visible; }
- (NSPanel *)panel { return _panel; }
- (NSArray<OWMenuBarItem *> *)results { return _results ?: @[]; }

- (instancetype)init {
    if ((self = [super init])) {
        NSWorkspace *ws = NSWorkspace.sharedWorkspace;
        [ws.notificationCenter addObserver:self selector:@selector(environmentChanged:)
                                      name:NSWorkspaceActiveSpaceDidChangeNotification object:nil];
    }
    return self;
}
- (void)environmentChanged:(NSNotification *)n { [self hide]; }

- (void)build {
    if (_panel) return;
    _panel = [[OWSearchPanel alloc] initWithContentRect:NSMakeRect(0, 0, kWidth, kFieldH)
        styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
        backing:NSBackingStoreBuffered defer:NO];
    _panel.floatingPanel = YES;                  // before level: it resets the level
    _panel.level = NSStatusWindowLevel;
    _panel.opaque = NO;
    _panel.backgroundColor = NSColor.clearColor;
    _panel.hasShadow = YES;
    _panel.hidesOnDeactivate = NO;
    _panel.releasedWhenClosed = NO;
    _panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    _panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorFullScreenAuxiliary | NSWindowCollectionBehaviorIgnoresCycle;
    _panel.delegate = self;
    __weak OWSearchController *weak = self;
    _panel.onKey = ^(NSEvent *e, BOOL *handled) { *handled = [weak handleKey:e]; };

    NSVisualEffectView *fx = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, kWidth, kFieldH)];
    fx.material = NSVisualEffectMaterialHUDWindow;
    fx.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    fx.state = NSVisualEffectStateActive;
    fx.wantsLayer = YES;
    fx.layer.cornerRadius = 12;
    fx.layer.masksToBounds = YES;
    fx.layer.backgroundColor = hex(0x14151a, 0.93).CGColor;     // graphite tint over the blur
    fx.layer.borderWidth = 0.5;
    fx.layer.borderColor = hex(0xf2ede4, 0.16).CGColor;
    _panel.contentView = fx;

    _field = [NSTextField new];
    _field.bordered = NO;
    _field.drawsBackground = NO;
    _field.focusRingType = NSFocusRingTypeNone;
    _field.font = sansFont(20, NSFontWeightRegular);
    _field.textColor = warmWhite();
    _field.placeholderAttributedString = [[NSAttributedString alloc] initWithString:@"Search menu bar items"
        attributes:@{NSFontAttributeName: _field.font, NSForegroundColorAttributeName: hex(0xf2ede4, 0.35)}];
    _field.delegate = self;
    _field.cell.usesSingleLineMode = YES;
    [fx addSubview:_field];

    _table = [NSTableView new];
    NSTableColumn *col = [[NSTableColumn alloc] initWithIdentifier:@"c"];
    col.resizingMask = NSTableColumnAutoresizingMask;
    [_table addTableColumn:col];
    _table.headerView = nil;
    _table.rowHeight = kRowH;
    _table.intercellSpacing = NSZeroSize;
    _table.backgroundColor = NSColor.clearColor;
    _table.selectionHighlightStyle = NSTableViewSelectionHighlightStyleRegular;
    _table.dataSource = self;
    _table.delegate = self;
    _table.target = self;
    _table.action = @selector(rowClicked:);
    _table.focusRingType = NSFocusRingTypeNone;
    _scroll = [NSScrollView new];
    _scroll.documentView = _table;
    _scroll.drawsBackground = NO;
    _scroll.hasVerticalScroller = YES;
    _scroll.scrollerStyle = NSScrollerStyleOverlay;
    [fx addSubview:_scroll];

    _empty = [NSTextField labelWithString:@""];
    _empty.alignment = NSTextAlignmentCenter;
    _empty.textColor = dimText();
    _empty.font = monoFont(11);
    [fx addSubview:_empty];
}

#pragma mark Show / hide

- (void)show {
    [self build];
    BOOL sr = OWHasScreenRecording();
    _all = [OWListMenuBarItems(NO) filteredArrayUsingPredicate:
            [NSPredicate predicateWithBlock:^BOOL(OWMenuBarItem *it, id _) { return !it.own; }]];
    _images = [NSMutableDictionary dictionary];
    if (sr) for (OWMenuBarItem *it in _all) {
        NSImage *img = OWCaptureItemImage(it);
        if (img) _images[it.itemId] = img;
    }
    _field.stringValue = @"";
    [self refilter];
    [self placeOnMouseScreen];
    [_panel orderFrontRegardless];
    [_panel makeKeyWindow];
    [_panel makeFirstResponder:_field];
    ((NSTextView *)_field.currentEditor).insertionPointColor = amber();
    _visible = YES;
}

- (void)hide {
    if (!_visible) return;
    _visible = NO;
    [_panel orderOut:nil];
    _all = nil; _results = nil; _images = nil;
    [_table reloadData];
}

- (void)windowDidResignKey:(NSNotification *)n { [self hide]; }

#pragma mark Filtering

// Same rule as menubar.search: case-insensitive substring of owner or title.
static BOOL itemMatches(OWMenuBarItem *it, NSString *q) {
    if (q.length == 0) return YES;
    return [it.owner rangeOfString:q options:NSCaseInsensitiveSearch | NSDiacriticInsensitiveSearch].location != NSNotFound ||
           [it.title rangeOfString:q options:NSCaseInsensitiveSearch | NSDiacriticInsensitiveSearch].location != NSNotFound;
}

- (void)refilter {
    NSString *q = [_field.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
    NSMutableArray *out = [NSMutableArray array];
    for (OWMenuBarItem *it in _all) if (itemMatches(it, q)) [out addObject:it];
    _results = out;
    [_table reloadData];
    if (out.count) [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
    _empty.stringValue = out.count ? @"" : (_all.count ? @"NO MATCHES" : @"NO MENU BAR ITEMS");
    [self layoutPanel];
}

- (void)setQuery:(NSString *)q { _field.stringValue = q; [self refilter]; }
- (void)controlTextDidChange:(NSNotification *)n { [self refilter]; }

#pragma mark Layout

- (void)layoutPanel {
    NSInteger rows = MIN((NSInteger)_results.count, (NSInteger)kMaxRows);
    BOOL showEmpty = _results.count == 0;
    CGFloat listH = showEmpty ? 44 : rows * kRowH + 6;
    CGFloat h = kFieldH + listH + 1;
    NSRect old = _panel.frame;
    NSRect f = NSMakeRect(old.origin.x, NSMaxY(old) - h, kWidth, h);
    [_panel setFrame:f display:YES];
    NSView *c = _panel.contentView;
    c.frame = NSMakeRect(0, 0, kWidth, h);
    _field.frame = NSMakeRect(20, h - kFieldH + 12, kWidth - 40, 28);
    _scroll.frame = NSMakeRect(0, 3, kWidth, showEmpty ? 0 : rows * kRowH);
    _scroll.hidden = showEmpty;
    _empty.frame = NSMakeRect(0, 12, kWidth, 16);
    _empty.hidden = !showEmpty;
    _table.tableColumns.firstObject.width = kWidth;
}

- (void)placeOnMouseScreen {
    NSScreen *screen = NSScreen.mainScreen ?: NSScreen.screens.firstObject;
    NSPoint m = NSEvent.mouseLocation;
    for (NSScreen *s in NSScreen.screens) {
        NSRect f = s.frame;   // inclusive edges: the pointer sits on the top edge in the menu bar
        if (m.x >= NSMinX(f) && m.x <= NSMaxX(f) && m.y >= NSMinY(f) && m.y <= NSMaxY(f)) screen = s;
    }
    NSRect sf = screen.frame;
    CGFloat h = _panel.frame.size.height;
    CGFloat top = NSMaxY(sf) - sf.size.height * 0.22;
    [_panel setFrame:NSMakeRect(NSMidX(sf) - kWidth / 2, top - h, kWidth, h) display:NO];
    [self layoutPanel];
}

#pragma mark Table

- (NSInteger)numberOfRowsInTableView:(NSTableView *)t { return _results.count; }
- (NSTableRowView *)tableView:(NSTableView *)t rowViewForRow:(NSInteger)row { return [OWSearchRowView new]; }
- (NSView *)tableView:(NSTableView *)t viewForTableColumn:(NSTableColumn *)c row:(NSInteger)row {
    OWSearchCell *cell = [t makeViewWithIdentifier:@"cell" owner:self];
    if (!cell) { cell = [[OWSearchCell alloc] initWithFrame:NSMakeRect(0, 0, kWidth, kRowH)]; cell.identifier = @"cell"; }
    OWMenuBarItem *it = _results[row];
    [cell configureWithItem:it image:_images[it.itemId]];
    return cell;
}
- (void)rowClicked:(id)sender { [self activateSelectionRight:NO]; }
- (void)selectRow:(NSInteger)i {
    if (i < 0 || i >= (NSInteger)_results.count) return;
    [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:i] byExtendingSelection:NO];
    [_table scrollRowToVisible:i];
}

#pragma mark Keys / activation

// Returns YES when the event was consumed.
- (BOOL)handleKey:(NSEvent *)e {
    NSEventModifierFlags m = e.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    switch (e.keyCode) {
        case 53: [self hide]; return YES;                                   // Escape
        case 125: [self selectRow:_table.selectedRow + 1]; return YES;      // Down
        case 126: [self selectRow:MAX(_table.selectedRow - 1, 0)]; return YES;
        case 36: case 76:                                                   // Return / Enter
            [self activateSelectionRight:(m & NSEventModifierFlagCommand) != 0];
            return YES;
    }
    return NO;
}

- (void)activateSelectionRight:(BOOL)right {
    NSInteger row = _table.selectedRow;
    if (row < 0 || row >= (NSInteger)_results.count) return;
    OWMenuBarItem *item = _results[row];
    [self hide];
    OWClickItem(item, right, ^(NSString *error) {
        if (error) NSLog(@"openwindow-menubar: search click on %@ failed: %@", item.itemId, error);
    });
}
@end

#pragma mark - Public

void OWSearchPanelInstall(void) {
    OWRegister(@"menubar.search.show", ^id(NSDictionary *p, NSString **error) {
        [OWSearchController.shared show];
        return [NSNull null];
    });
    OWRegister(@"menubar.search.hide", ^id(NSDictionary *p, NSString **error) {
        [OWSearchController.shared hide];
        return [NSNull null];
    });
}

#ifdef OW_TESTING
void OWSearchTestShow(void) { [OWSearchController.shared show]; }
void OWSearchTestHide(void) { [OWSearchController.shared hide]; }
BOOL OWSearchTestVisible(void) { return OWSearchController.shared.visible; }
void OWSearchTestSetQuery(NSString *q) { [OWSearchController.shared setQuery:q]; }
NSArray<NSString *> *OWSearchTestResultIds(void) {
    NSMutableArray *a = [NSMutableArray array];
    for (OWMenuBarItem *it in OWSearchController.shared.results) [a addObject:it.itemId];
    return a;
}
void OWSearchTestSelect(NSInteger i) { [OWSearchController.shared selectRow:i]; }
void OWSearchTestActivate(BOOL right) { [OWSearchController.shared activateSelectionRight:right]; }
NSPanel *OWSearchTestPanel(void) { return OWSearchController.shared.panel; }
// Sends a key through the panel's real key routing (Escape 53, Down 125, Up 126, Return 36).
BOOL OWSearchTestKey(unsigned short code, BOOL cmd) {
    NSPanel *p = OWSearchController.shared.panel;
    NSEvent *e = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
        modifierFlags:cmd ? NSEventModifierFlagCommand : 0 timestamp:0 windowNumber:p.windowNumber
        context:nil characters:@"" charactersIgnoringModifiers:@"" isARepeat:NO keyCode:code];
    return [OWSearchController.shared handleKey:e];
}
#endif
