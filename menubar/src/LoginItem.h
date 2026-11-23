#import <Foundation/Foundation.h>
#pragma once
// Owner: NativeCore. Launch at login via a LaunchAgent plist written to ~/Library/LaunchAgents
// (the helper is a bare executable, so SMAppService main-app registration does not apply).
BOOL OWLoginItemIsEnabled(void);
BOOL OWLoginItemSetEnabled(BOOL enabled, NSString *_Nullable *_Nullable error);
void OWLoginItemInstall(void);
