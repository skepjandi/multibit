#pragma once
#import <Foundation/Foundation.h>

// Maccy-style clipboard quick-access panel. Registers menubar.clipboard.toggle (the daemon binds
// it to a hotkey and forwards it here). History and search come from the daemon's clipboard.*.
void OWClipboardPanelInstall(void);
