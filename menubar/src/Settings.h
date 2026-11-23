#pragma once
#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

// Owner: NativeCore. Settings live in <data dir>/menubar.json (see docs/wiki/menu-bar.md for the
// schema). Missing keys fall back to defaults; values are validated/clamped on set.
extern NSNotificationName const OWSettingsChangedNotification;

// Deep copy of the full effective settings (all keys present).
NSDictionary *OWSettingsCurrent(void);
// Convenience typed accessors for dotted paths, e.g. OWSettingBool(@"appearance.shadow").
BOOL OWSettingBool(NSString *path);
double OWSettingNumber(NSString *path);
NSString *OWSettingString(NSString *path);

// Registers menubar.settings.get/set and loads the file. Call once at startup.
void OWSettingsInstall(void);

NS_ASSUME_NONNULL_END
