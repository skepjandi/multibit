// STUB (NativeCore replaces).
#import "Settings.h"
NSNotificationName const OWSettingsChangedNotification = @"OWSettingsChanged";
NSDictionary *OWSettingsCurrent(void) { return @{}; }
BOOL OWSettingBool(NSString *path) { return NO; }
double OWSettingNumber(NSString *path) { return 0; }
NSString *OWSettingString(NSString *path) { return @""; }
void OWSettingsInstall(void) {}
