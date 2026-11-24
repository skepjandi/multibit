#pragma once
#import <Foundation/Foundation.h>
NS_ASSUME_NONNULL_BEGIN
// Owner: NativeCore. Menu bar item spacing via the NSStatusItemSpacing / NSStatusItemSelectionPadding
// global defaults; relaunches affected apps (never system apps). Registers menubar.spacing.*.
void OWSpacingInstall(void);
// Pure validation (unit-tested): both values must be integers 0...16. nil on success, else message.
NSString *_Nullable OWSpacingValidate(id spacing, id padding);
// True for apps that must never be relaunched (system apps, no bundle, ourselves).
BOOL OWSpacingShouldSkip(NSString *_Nullable bundleID, NSString *_Nullable bundlePath, BOOL isSelf);
NS_ASSUME_NONNULL_END
