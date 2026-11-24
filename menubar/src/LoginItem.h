#import <Foundation/Foundation.h>
#pragma once
NS_ASSUME_NONNULL_BEGIN
// Owner: NativeCore. Launch at login via a LaunchAgent plist written to ~/Library/LaunchAgents
// (the helper is a bare executable, so SMAppService main-app registration does not apply).
// OPENWINDOW_MENUBAR_LOGIN_DIR overrides the directory; OPENWINDOW_MENUBAR_DRY_RUN=1 writes nothing.
extern NSString *const OWLoginItemLabel;
BOOL OWLoginItemIsEnabled(void);
BOOL OWLoginItemSetEnabled(BOOL enabled, NSString *_Nullable *_Nullable error);
void OWLoginItemInstall(void);

// Additive: reported by menubar.status as `login_item`.
NSDictionary *OWLoginItemStatus(void);
// Pure helpers (unit-tested).
NSString *OWLoginItemPlistPath(void);
NSDictionary *OWLoginItemPlist(NSString *executablePath);
// Writes the plist into `dir` (created if needed); returns its path or nil + *error.
NSString *_Nullable OWLoginItemWritePlist(NSString *dir, NSString *executablePath, NSString *_Nullable *_Nullable error);
BOOL OWDryRun(void);
NS_ASSUME_NONNULL_END
