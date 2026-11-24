#pragma once
#import <Cocoa/Cocoa.h>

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

// --- additive API -------------------------------------------------------------------------

// Programmatic equivalent of menubar.settings.set (main thread). Validates, persists, and posts
// OWSettingsChangedNotification when something changed. NO + *error on failure (nothing changes).
BOOL OWSettingsSet(NSDictionary *patch, NSString *_Nullable *_Nullable error);
// Why the settings file could not be used at startup (defaults are in effect), else nil.
NSString *_Nullable OWSettingsLoadError(void);
// Directory holding menubar.json (OPENWINDOW_MENUBAR_DATA_DIR or ~/Library/Application Support/openwindow).
NSString *OWSettingsDataDir(void);

// Pure helpers (also unit-tested).
NSDictionary *OWSettingsDefaults(void);
// Deep-merges `patch` over `base` after validating and clamping every leaf. nil + *error on the
// first problem (unknown key names the dotted path; bad enum/type/colour names the field).
NSDictionary *_Nullable OWSettingsMerge(NSDictionary *base, NSDictionary *patch, NSString *_Nullable *_Nullable error);
// "#RRGGBB" or "#RRGGBBAA" -> components in 0..1 (alpha 1 for the short form).
BOOL OWParseColor(NSString *hex, double rgba[_Nonnull 4]);
// Colour stored at a dotted settings path (for example @"appearance.tint.color"); clear on parse failure.
NSColor *OWColorSetting(NSString *path);

NS_ASSUME_NONNULL_END
