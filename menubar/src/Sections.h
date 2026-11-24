#pragma once
#import <Cocoa/Cocoa.h>

NS_ASSUME_NONNULL_BEGIN

// Owner: NativeCore. The control items and the expand/collapse state.
// Layout, left to right: [always-hidden items] <always divider> [hidden items] <hidden divider>
// <toggle icon> [visible items]. A collapsed divider has a huge length, pushing everything to its
// left off-screen. The toggle always stays visible.
typedef NS_ENUM(NSInteger, OWSection) {
    OWSectionVisible = 0,
    OWSectionHidden = 1,
    OWSectionAlwaysHidden = 2,
};

extern NSNotificationName const OWSectionsChangedNotification;   // userInfo: @"section" (name), @"expanded" (BOOL)

NSString *OWSectionName(OWSection s);                      // "visible" / "hidden" / "always_hidden"
BOOL OWSectionFromName(NSString *name, OWSection *out);
// True when items of the section are on screen (also true when the manager is disabled).
BOOL OWSectionIsExpanded(OWSection s);
// Raw expand/collapse of the divider (ignores use_bar). Expanding always-hidden also expands hidden;
// collapsing hidden also collapses always-hidden. `reason` is for logging.
void OWSetSectionExpanded(OWSection s, BOOL expanded, NSString *reason);
// Global frame of the divider's status item window (origin top-left); the real huge frame while
// collapsed. Zero rect when the item does not exist.
CGRect OWDividerFrame(OWSection divider);

void OWSectionsInstall(void);                              // creates NSStatusItems, registers menubar.show/hide/toggle, divider_icons.toggle

// --- additive API -------------------------------------------------------------------------

// Frame of the toggle icon's window (same coordinates as OWDividerFrame).
CGRect OWToggleItemFrame(void);
// Honors `use_bar`: reveals/hides via the separate bar instead of expanding in place. Posts
// OWSectionsChangedNotification in both modes. Triggers use this for all user-facing reveals.
void OWRevealSection(OWSection s, BOOL reveal, NSString *reason);
BOOL OWSectionIsRevealed(OWSection s);
// Restores everything (expanded) and removes the status items. Called on exit.
void OWSectionsShutdown(void);

NS_ASSUME_NONNULL_END
