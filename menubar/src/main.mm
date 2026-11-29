#import <Cocoa/Cocoa.h>
#import "Appearance.h"
#import "ClipboardPanel.h"
#import "IceBar.h"
#import "Items.h"
#import "LoginItem.h"
#import "Sections.h"
#import "SearchPanel.h"
#import "Server.h"
#import "Settings.h"
#import "Spacing.h"
#import "Triggers.h"

// MultiBit menu bar helper: an accessory (no Dock icon) AppKit process that owns the status
// items, event monitors and overlay windows. The daemon proxies `menubar.*` requests to it.
// Environment: MULTIBIT_MENUBAR_SOCKET, MULTIBIT_MENUBAR_DATA_DIR, MULTIBIT_MENUBAR_DRY_RUN,
// MULTIBIT_MENUBAR_LOGIN_DIR (all optional; used by tests).
int main(int argc, const char *argv[]) {
    @autoreleasepool {
        for (int i = 1; i < argc; i++) {
            if (strcmp(argv[i], "--version") == 0) {
                printf("multibit-menubar %s\n", OW_MENUBAR_VERSION);
                return 0;
            }
            if (strcmp(argv[i], "--help") == 0 || strcmp(argv[i], "-h") == 0) {
                printf("usage: multibit-menubar [--version]\n"
                       "Serves menubar.* JSON-lines requests on %s\n", OWServerSocketPath());
                return 0;
            }
        }
        // Single instance: claims the socket (exit 1 if a helper already answers) before any UI exists.
        OWServerPrepare();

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
        OWClipboardPanelInstall();
        OWServerStart();   // last: only accept requests once every method is registered

        [app run];
    }
    return 0;
}
