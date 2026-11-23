#pragma once
#import <Cocoa/Cocoa.h>

NS_ASSUME_NONNULL_BEGIN

// Owner: NativeCore. The control items (toggle icon + hidden divider + always-hidden divider)
// and the expand/collapse state.
typedef NS_ENUM(NSInteger, OWSection) {
    OWSectionVisible = 0,
    OWSectionHidden = 1,
    OWSectionAlwaysHidden = 2,
};

extern NSNotificationName const OWSectionsChangedNotification;   // userInfo: @"section", @"expanded"

NSString *OWSectionName(OWSection s);                      // "visible" / "hidden" / "always_hidden"
BOOL OWSectionFromName(NSString *name, OWSection *out);
BOOL OWSectionIsExpanded(OWSection s);
// Expands (items visible) or collapses (items pushed off-screen). `reason` is for logging.
void OWSetSectionExpanded(OWSection s, BOOL expanded, NSString *reason);
// Global x range [minX, maxX) in screen coordinates occupied by the control items, used by the
// item classifier to decide which section a status item belongs to. Zero rect when unknown.
CGRect OWDividerFrame(OWSection divider);                  // hidden or always-hidden divider

void OWSectionsInstall(void);                              // creates NSStatusItems, registers menubar.show/hide/toggle, divider_icons.toggle

NS_ASSUME_NONNULL_END
