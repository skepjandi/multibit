#import <Cocoa/Cocoa.h>
#import <Carbon/Carbon.h>
#import "ClipboardPanel.h"
#import "ClipboardLogic.h"
#import "DaemonClient.h"
#import "Items.h"
#import "PanelKit.h"
#import "Registry.h"

// Maccy-style quick access to the clipboard history. The daemon owns the history (clipboard.*);
// this panel only lists it, filters it (the daemon's search), and on selection asks the daemon to
// put the entry on the system clipboard and then presses Cmd+V in the app that was frontmost.
// The panel never activates this helper, so that app keeps focus. The pointer is never touched:
// the paste is a keyboard event.

static const CGFloat kWidth = 640, kFieldH = 52, kRowH = 38, kMaxRows = 8, kFooterH = 26;
static const NSInteger kListLimit = 100;

#pragma mark - Row

@interface OWClipboardCell : NSView
- (void)configureWithEntry:(NSDictionary *)entry row:(NSInteger)row;
@end
@implementation OWClipboardCell {
    NSTextField *_title, *_pin, *_key;
}
- (instancetype)initWithFrame:(NSRect)f {
    if ((self = [super initWithFrame:f])) {
        _title = [NSTextField labelWithString:@""];
        _title.font = sansFont(13, NSFontWeightRegular);
        _title.textColor = warmWhite();
        _title.lineBreakMode = NSLineBreakByTruncatingTail;
        _pin = [NSTextField labelWithString:@""];
        _pin.alignment = NSTextAlignmentRight;
        _key = [NSTextField labelWithString:@""];
        _key.alignment = NSTextAlignmentRight;
        for (NSView *v in @[_title, _pin, _key]) [self addSubview:v];
    }
    return self;
}
static NSAttributedString *caption(NSString *s, NSColor *color) {
    return [[NSAttributedString alloc] initWithString:s attributes:@{
        NSFontAttributeName: monoFont(9.5), NSForegroundColorAttributeName: color, NSKernAttributeName: @1.2}];
}
- (void)configureWithEntry:(NSDictionary *)entry row:(NSInteger)row {
    NSString *preview = [entry[@"preview"] isKindOfClass:NSString.class] ? entry[@"preview"] : @"";
    _title.stringValue = OWClipboardPreviewLine(preview);
    BOOL pinned = [entry[@"pinned"] boolValue];
    _pin.attributedStringValue = caption(pinned ? @"PIN" : @"", accent());
    _key.attributedStringValue = caption(row < 9 ? [NSString stringWithFormat:@"\u2318%ld", (long)row + 1] : @"",
                                         hex(0xf2ede4, 0.4));
    [self setNeedsLayout:YES];
}
- (void)layout {
    [super layout];
    NSRect b = self.bounds;
    CGFloat keyW = 34, pinW = 34;
    _key.frame = NSMakeRect(b.size.width - keyW - 16, (b.size.height - 14) / 2, keyW, 14);
    _pin.frame = NSMakeRect(b.size.width - keyW - pinW - 20, (b.size.height - 14) / 2, pinW, 14);
    _title.frame = NSMakeRect(20, (b.size.height - 17) / 2, b.size.width - keyW - pinW - 52, 17);
}
@end

#pragma mark - Controller

@interface OWClipboardController : NSObject <NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate>
+ (instancetype)shared;
- (void)toggle;
@end

@implementation OWClipboardController {
    OWKeyPanel *_panel;
    NSTextField *_field, *_empty, *_footer;
    NSTableView *_table;
    NSScrollView *_scroll;
    NSArray<NSDictionary *> *_entries;
    NSString *_notice;          // shown in the footer until the next action
    BOOL _visible;
}

+ (instancetype)shared {
    static OWClipboardController *c; static dispatch_once_t once;
    dispatch_once(&once, ^{ c = [OWClipboardController new]; });
    return c;
}

- (instancetype)init {
    if ((self = [super init])) {
        [NSWorkspace.sharedWorkspace.notificationCenter addObserver:self selector:@selector(environmentChanged:)
            name:NSWorkspaceActiveSpaceDidChangeNotification object:nil];
    }
    return self;
}
- (void)environmentChanged:(NSNotification *)n { [self hide]; }

- (void)build {
    if (_panel) return;
    NSVisualEffectView *fx = nil;
    _panel = OWMakeGraphitePanel(kWidth, kFieldH, &fx);
    _panel.delegate = self;
    __weak OWClipboardController *weak = self;
    _panel.onKey = ^(NSEvent *e, BOOL *handled) { *handled = [weak handleKey:e]; };

    _field = [NSTextField new];
    _field.bordered = NO;
    _field.drawsBackground = NO;
    _field.focusRingType = NSFocusRingTypeNone;
    _field.font = sansFont(20, NSFontWeightRegular);
    _field.textColor = warmWhite();
    _field.placeholderAttributedString = [[NSAttributedString alloc] initWithString:@"Search clipboard history"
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

    _footer = [NSTextField labelWithString:@""];
    _footer.alignment = NSTextAlignmentCenter;
    _footer.textColor = hex(0xf2ede4, 0.4);
    _footer.font = monoFont(9.5);
    _footer.lineBreakMode = NSLineBreakByTruncatingTail;
    [fx addSubview:_footer];
}

#pragma mark Show / hide

- (void)toggle {
    if (_visible) [self hide]; else [self show];
}

- (void)show {
    [self build];
    _field.stringValue = @"";
    _notice = nil;
    [self reloadKeepingId:nil];
    NSPoint o = OWPanelOriginOnMouseScreen(NSMakeSize(kWidth, _panel.frame.size.height));
    [_panel setFrameOrigin:o];
    [_panel orderFrontRegardless];
    [_panel makeKeyWindow];
    [_panel makeFirstResponder:_field];
    ((NSTextView *)_field.currentEditor).insertionPointColor = accent();
    _visible = YES;
}

- (void)hide {
    if (!_visible) return;
    _visible = NO;
    [_panel orderOut:nil];
    _entries = nil;
    [_table reloadData];
}

- (void)windowDidResignKey:(NSNotification *)n { [self hide]; }

#pragma mark Data

- (NSString *)query {
    return [_field.stringValue stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
}

// Re-reads the list from the daemon and keeps the row with `keepId` selected when it is still there.
- (void)reloadKeepingId:(NSNumber *)keepId {
    NSInteger previousRow = _table.selectedRow;
    NSString *error = nil;
    id list = OWDaemonCall(@"clipboard.list", @{@"query": [self query], @"limit": @(kListLimit)}, &error);
    NSMutableArray *rows = [NSMutableArray array];
    if ([list isKindOfClass:NSArray.class]) {
        for (id e in list) if ([e isKindOfClass:NSDictionary.class] && [e[@"id"] isKindOfClass:NSNumber.class]) [rows addObject:e];
    } else if (error) {
        _notice = [NSString stringWithFormat:@"clipboard: %@", error];
    }
    _entries = rows;
    [_table reloadData];
    NSInteger sel = 0;
    if (keepId) {
        for (NSUInteger i = 0; i < rows.count; i++) if ([rows[i][@"id"] isEqual:keepId]) { sel = (NSInteger)i; break; }
    } else if (previousRow >= 0) {
        sel = MIN(previousRow, (NSInteger)rows.count - 1);
    }
    if (rows.count) [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:sel] byExtendingSelection:NO];
    _empty.stringValue = rows.count ? @"" : (error ? @"CANNOT READ THE CLIPBOARD HISTORY"
                                             : [self query].length ? @"NO MATCHES" : @"NOTHING COPIED YET");
    [self layoutPanel];
}

- (NSDictionary *)selectedEntry {
    NSInteger row = _table.selectedRow;
    return row >= 0 && row < (NSInteger)_entries.count ? _entries[row] : nil;
}

- (void)controlTextDidChange:(NSNotification *)n { _notice = nil; [self reloadKeepingId:nil]; }

#pragma mark Layout

- (void)layoutPanel {
    NSInteger rows = MIN((NSInteger)_entries.count, (NSInteger)kMaxRows);
    BOOL showEmpty = _entries.count == 0;
    CGFloat listH = showEmpty ? 44 : rows * kRowH + 6;
    CGFloat h = kFieldH + listH + kFooterH + 1;
    NSRect old = _panel.frame;
    [_panel setFrame:NSMakeRect(old.origin.x, NSMaxY(old) - h, kWidth, h) display:YES];
    _panel.contentView.frame = NSMakeRect(0, 0, kWidth, h);
    _field.frame = NSMakeRect(20, h - kFieldH + 12, kWidth - 40, 28);
    _scroll.frame = NSMakeRect(0, kFooterH + 3, kWidth, showEmpty ? 0 : rows * kRowH);
    _scroll.hidden = showEmpty;
    _empty.frame = NSMakeRect(0, kFooterH + 14, kWidth, 16);
    _empty.hidden = !showEmpty;
    _footer.frame = NSMakeRect(16, 5, kWidth - 32, 14);
    _footer.stringValue = _notice ?: (OWHasAccessibility()
        ? @"\u21B5 PASTE   \u2325\u21B5 COPY   \u2318P PIN   \u2318\u232B DELETE   ESC CLOSE"
        : @"\u21B5 COPY ONLY: GRANT ACCESSIBILITY TO MULTIBIT TO PASTE   ESC CLOSE");
    _table.tableColumns.firstObject.width = kWidth;
}

#pragma mark Table

- (NSInteger)numberOfRowsInTableView:(NSTableView *)t { return _entries.count; }
- (NSTableRowView *)tableView:(NSTableView *)t rowViewForRow:(NSInteger)row { return [OWPanelRowView new]; }
- (NSView *)tableView:(NSTableView *)t viewForTableColumn:(NSTableColumn *)c row:(NSInteger)row {
    OWClipboardCell *cell = [t makeViewWithIdentifier:@"cell" owner:self];
    if (!cell) { cell = [[OWClipboardCell alloc] initWithFrame:NSMakeRect(0, 0, kWidth, kRowH)]; cell.identifier = @"cell"; }
    [cell configureWithEntry:_entries[row] row:row];
    return cell;
}
- (void)rowClicked:(id)sender { [self activateRow:_table.clickedRow paste:YES]; }
- (void)selectRow:(NSInteger)i {
    if (i < 0 || i >= (NSInteger)_entries.count) return;
    [_table selectRowIndexes:[NSIndexSet indexSetWithIndex:i] byExtendingSelection:NO];
    [_table scrollRowToVisible:i];
}

#pragma mark Keys / actions

// Returns YES when the event was consumed.
- (BOOL)handleKey:(NSEvent *)e {
    NSEventModifierFlags m = e.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    BOOL cmd = (m & NSEventModifierFlagCommand) != 0, opt = (m & NSEventModifierFlagOption) != 0;
    switch (e.keyCode) {
        case kVK_Escape: [self hide]; return YES;
        case kVK_DownArrow: [self selectRow:_table.selectedRow + 1]; return YES;
        case kVK_UpArrow: [self selectRow:MAX(_table.selectedRow - 1, 0)]; return YES;
        case kVK_Return: case kVK_ANSI_KeypadEnter: [self activateRow:_table.selectedRow paste:!opt]; return YES;
        case kVK_Delete: if (cmd) { [self removeSelected]; return YES; } break;
    }
    if (cmd) {
        NSString *chars = e.charactersIgnoringModifiers;
        NSInteger quick = OWClipboardQuickRow(chars);
        if (quick >= 0) { [self activateRow:quick paste:YES]; return YES; }
        if ([chars isEqualToString:@"p"]) { [self togglePinSelected]; return YES; }
    }
    return NO;
}

- (void)togglePinSelected {
    NSDictionary *e = [self selectedEntry];
    if (!e) return;
    NSString *error = nil;
    OWDaemonCall(@"clipboard.pin", @{@"id": e[@"id"], @"pinned": @(![e[@"pinned"] boolValue])}, &error);
    _notice = error ? [NSString stringWithFormat:@"pin failed: %@", error] : nil;
    [self reloadKeepingId:e[@"id"]];
}

- (void)removeSelected {
    NSDictionary *e = [self selectedEntry];
    if (!e) return;
    NSString *error = nil;
    OWDaemonCall(@"clipboard.remove", @{@"id": e[@"id"]}, &error);
    _notice = error ? [NSString stringWithFormat:@"delete failed: %@", error] : nil;
    [self reloadKeepingId:nil];
}

// Cmd+V in whichever app has keyboard focus. A keyboard event: it never moves the pointer.
static void PressPaste(void) {
    CGEventSourceRef src = CGEventSourceCreate(kCGEventSourceStateCombinedSessionState);
    for (int down = 1; down >= 0; down--) {
        CGEventRef ev = CGEventCreateKeyboardEvent(src, (CGKeyCode)kVK_ANSI_V, down);
        if (!ev) continue;
        CGEventSetFlags(ev, kCGEventFlagMaskCommand);
        CGEventPost(kCGHIDEventTap, ev);
        CFRelease(ev);
    }
    if (src) CFRelease(src);
}

- (void)activateRow:(NSInteger)row paste:(BOOL)paste {
    if (row < 0 || row >= (NSInteger)_entries.count) return;
    NSNumber *entryId = _entries[row][@"id"];
    NSString *error = nil;
    OWDaemonCall(@"clipboard.copy", @{@"id": entryId}, &error);
    if (error) {   // keep the panel open so the reason is visible
        _notice = [NSString stringWithFormat:@"copy failed: %@", error];
        [self layoutPanel];
        return;
    }
    [self hide];
    if (paste && OWHasAccessibility()) {
        // Let the previously active app take key focus back before the keystroke arrives.
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 80 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ PressPaste(); });
    }
}
@end

#pragma mark - Public

void OWClipboardPanelInstall(void) {
    OWRegister(@"menubar.clipboard.toggle", ^id(NSDictionary *p, NSString **error) {
        // Answer first: show() calls back into the daemon, which is still waiting for this reply.
        dispatch_async(dispatch_get_main_queue(), ^{ [OWClipboardController.shared toggle]; });
        return [NSNull null];
    });
}
