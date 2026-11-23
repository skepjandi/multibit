// STUB (NativeCore replaces).
#import "Items.h"
@implementation OWMenuBarItem
- (NSDictionary *)jsonDictionary { return @{}; }
@end
NSArray<OWMenuBarItem *> *OWListMenuBarItems(BOOL includeOwn) { return @[]; }
OWMenuBarItem *OWFindItem(NSString *itemId) { return nil; }
NSImage *OWCaptureItemImage(OWMenuBarItem *item) { return nil; }
void OWClickItem(OWMenuBarItem *item, BOOL rightButton, void (^done)(NSString *)) { if (done) done(@"not implemented"); }
void OWMoveItem(OWMenuBarItem *item, OWSection section, OWMenuBarItem *before, OWMenuBarItem *after, void (^done)(NSString *)) { if (done) done(@"not implemented"); }
BOOL OWHasAccessibility(void) { return NO; }
BOOL OWHasScreenRecording(void) { return NO; }
void OWItemsInstall(void) {}
