#pragma once
// Owner: NativeItems. Pure (OS-free) logic behind Items.mm so it can be unit-tested without a
// window server: section classification, search matching, id parsing, geometry.
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import "Sections.h"

NS_ASSUME_NONNULL_BEGIN

// kCGStatusWindowLevel; status item windows live on this layer.
static const int OWStatusWindowLayer = 25;

// Only x is used: a rect whose width and height are zero means "divider not present".
BOOL OWDividerPresent(CGRect divider);
// -1: item is left of the divider, +1: right of it. Works for a collapsed divider whose window is
// enormous (items are pushed left of it, off-screen) because only the order is compared.
int OWSideOfDivider(CGRect item, CGRect divider);
// right of hidden divider -> visible; between dividers -> hidden; left of the always-hidden
// divider (when present) -> always hidden. No hidden divider -> everything is visible.
OWSection OWClassifyFrame(CGRect item, CGRect hiddenDivider, CGRect alwaysHiddenDivider);

// "<pid>:<windowID>"
NSString *OWMakeItemId(pid_t pid, CGWindowID windowID);
BOOL OWParseItemId(NSString *itemId, pid_t *_Nullable pid, CGWindowID *_Nullable windowID);

// Case-insensitive, diacritic-insensitive substring over owner, title and bundle id. Empty query
// matches everything.
BOOL OWItemMatchesQuery(NSString *owner, NSString *title, NSString *_Nullable bundleID, NSString *query);

// macOS pins the clock and the Control Center / notification centre icons; everything else in
// the menu bar can be Cmd-dragged. `name` is the window name or accessibility title.
BOOL OWItemIsMovable(NSString *_Nullable bundleID, NSString *_Nullable name);

// True when a layer-25 window looks like a status item (menu bar band, plausible size) and not a
// popup. `displays` are NSValue-wrapped CGRects in global top-left coordinates. Own-process
// windows count only when narrow, so full-width overlays are not mistaken for items.
BOOL OWLooksLikeStatusItem(CGRect frame, BOOL ownProcess, NSString *_Nullable name, NSArray<NSValue *> *displays);

// Index into `displays` owning the item's menu bar band, or -1. Items pushed off-screen
// horizontally are assigned by their y band (and, when that is ambiguous, the first display).
NSInteger OWDisplayIndexForFrame(CGRect frame, NSArray<NSValue *> *displays);
BOOL OWFrameOnScreen(CGRect frame, NSArray<NSValue *> *displays);   // centre x within a display

// macOS never draws status items left of a display's notch (they overflow and stay hidden even
// though their windows keep a frame). `notchRightEdge` is NAN for displays without a notch.
BOOL OWHiddenByNotch(CGRect item, CGRect display, CGFloat notchRightEdge);

// Rect of an accessibility element (top-left coords) belongs to a window frame: centre inside
// the (slightly inflated) window frame.
BOOL OWAXFrameMatchesWindow(CGRect axFrame, CGRect windowFrame);

// Cursor x at which a Cmd-drag of an item `itemWidth` wide should be released so that it lands
// in `section`, or relative to a neighbour. Returns NO + error when the target is impossible.
BOOL OWMoveTargetX(OWSection section, CGRect hiddenDivider, CGRect alwaysHiddenDivider, const CGRect *_Nullable before,
                   const CGRect *_Nullable after, CGFloat *outX, NSString *_Nullable *_Nonnull error);

NS_ASSUME_NONNULL_END
