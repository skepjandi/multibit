#import <Cocoa/Cocoa.h>
#import "Appearance.h"
#import "IceBar.h"
#import "Items.h"
#import "LoginItem.h"
#import "Sections.h"
#import "SearchPanel.h"
#import "Server.h"
#import "Settings.h"
#import "Spacing.h"
#import "Triggers.h"

// OpenWindow menu bar helper: an accessory (no Dock icon) AppKit process that owns the status
// items, event monitors and overlay windows. The daemon proxies `menubar.*` requests to it.
int main(int argc, const char *argv[]) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];

        // Order matters: settings first (everything reads them), then sections (control items),
        // then the modules that depend on sections/items.
        OWSettingsInstall();
        OWSectionsInstall();
        OWItemsInstall();
        OWTriggersInstall();
        OWSpacingInstall();
        OWLoginItemInstall();
        OWAppearanceInstall();
        OWBarInstall();
        OWSearchPanelInstall();
        OWServerStart();   // last: only accept requests once every method is registered

        [app run];
    }
    return 0;
}
