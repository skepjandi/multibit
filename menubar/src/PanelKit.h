#pragma once
#import <Cocoa/Cocoa.h>

NS_ASSUME_NONNULL_BEGIN

// Shared look and key routing for the helper's Spotlight-style panels (search, clipboard).
// Look follows ui/DESIGN.md: graphite surface, one indigo accent, mono letter-spaced captions.

static inline NSColor *hex(uint32_t rgb, CGFloat a) {
    return [NSColor colorWithSRGBRed:((rgb >> 16) & 255) / 255.0 green:((rgb >> 8) & 255) / 255.0
                                blue:(rgb & 255) / 255.0 alpha:a];
}
static inline NSColor *accent(void) { return hex(0x8d8cff, 1); }
static inline NSColor *warmWhite(void) { return hex(0xf2ede4, 1); }
static inline NSColor *dimText(void) { return hex(0xf2ede4, 0.55); }

static inline NSFont *monoFont(CGFloat size) {
    NSFont *f = [NSFont fontWithName:@"IBMPlexMono" size:size];
    return f ?: [NSFont monospacedSystemFontOfSize:size weight:NSFontWeightRegular];
}
static inline NSFont *sansFont(CGFloat size, NSFontWeight w) {
    NSFont *f = [NSFont fontWithName:@"IBMPlexSans" size:size];
    return f ?: [NSFont systemFontOfSize:size weight:w];
}

// Table row with the accent selection bar.
@interface OWPanelRowView : NSTableRowView @end

// Borderless key-capable panel that never activates the helper; key-downs go to `onKey` first
// (set *handled to consume), so Escape, arrows and shortcuts work while a text field has focus.
@interface OWKeyPanel : NSPanel
@property (nonatomic, copy) void (^onKey)(NSEvent *e, BOOL *handled);
@end

// A floating, non-activating panel on every Space with the graphite blurred surface as its
// content view (returned through `surface`).
OWKeyPanel *OWMakeGraphitePanel(CGFloat width, CGFloat height, NSVisualEffectView *_Nullable *_Nullable surface);

// Frame origin that centres a panel of `size` horizontally on the screen holding the pointer
// (read-only), 22% below the top edge. The pointer is never moved.
NSPoint OWPanelOriginOnMouseScreen(NSSize size);

NS_ASSUME_NONNULL_END
