#pragma once
// Owner: NativeVisual. Menu bar tint / shadow / border / shape overlay windows, one per screen.
// Reads settings.appearance via Settings.h and re-applies on OWSettingsChangedNotification and on
// screen/space/wallpaper changes. No protocol methods of its own (driven by settings).
void OWAppearanceInstall(void);
