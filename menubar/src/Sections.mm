// STUB (NativeCore replaces).
#import "Sections.h"
NSNotificationName const OWSectionsChangedNotification = @"OWSectionsChanged";
NSString *OWSectionName(OWSection s) { return @"visible"; }
BOOL OWSectionFromName(NSString *name, OWSection *out) { return NO; }
BOOL OWSectionIsExpanded(OWSection s) { return YES; }
void OWSetSectionExpanded(OWSection s, BOOL expanded, NSString *reason) {}
CGRect OWDividerFrame(OWSection divider) { return CGRectZero; }
void OWSectionsInstall(void) {}
