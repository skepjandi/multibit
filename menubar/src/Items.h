#pragma once
#import <Cocoa/Cocoa.h>
#import "Sections.h"

NS_ASSUME_NONNULL_BEGIN

// Owner: NativeItems. Enumerates every menu bar status item (CGWindowList, layer
// kCGStatusWindowLevel), classifies it into a section from its position relative to the
// dividers, captures its image, clicks it and moves it.
@interface OWMenuBarItem : NSObject
@property (nonatomic, copy) NSString *itemId;          // "<pid>:<windowID>"
@property (nonatomic) CGWindowID windowID;
@property (nonatomic) pid_t pid;
@property (nonatomic, copy) NSString *owner;
@property (nonatomic, copy, nullable) NSString *bundleID;
@property (nonatomic, copy) NSString *title;           // empty without Screen Recording
@property (nonatomic) OWSection section;
@property (nonatomic) CGDirectDisplayID display;
@property (nonatomic) CGRect frame;                    // global screen coords, origin top-left
@property (nonatomic) BOOL own;                        // one of our control items
@property (nonatomic) BOOL movable;
@property (nonatomic) BOOL hiddenBySystem;            // on a notch display, left of the notch: macOS does not draw it
@property (nonatomic) BOOL hiddenOffscreen;            // currently pushed off-screen by a divider
- (NSDictionary *)jsonDictionary;
@end

NSArray<OWMenuBarItem *> *OWListMenuBarItems(BOOL includeOwn);
OWMenuBarItem *_Nullable OWFindItem(NSString *itemId);
// nil when Screen Recording is not granted or the item is off-screen and cannot be captured.
NSImage *_Nullable OWCaptureItemImage(OWMenuBarItem *item);
// Same with the protocol error text ("screen recording permission required", ...) in *reason.
NSImage *_Nullable OWCaptureItemImageWithReason(OWMenuBarItem *item, NSString *_Nullable *_Nullable reason);
// {png_base64,width,height,scale} for menubar.item_image; nil with *error set on failure.
NSDictionary *_Nullable OWItemImagePayload(OWMenuBarItem *item, NSString *_Nullable *_Nonnull error);
// Reveals the item if needed, posts the click (Accessibility required), then restores state.
// `done` is called on the main thread with nil on success.
void OWClickItem(OWMenuBarItem *item, BOOL rightButton, void (^_Nullable done)(NSString *_Nullable error));
// Cmd-drag the item to `section`, optionally before/after another item. Async; `done` on main.
void OWMoveItem(OWMenuBarItem *item, OWSection section, OWMenuBarItem *_Nullable before,
                OWMenuBarItem *_Nullable after, void (^_Nullable done)(NSString *_Nullable error));

BOOL OWHasAccessibility(void);
BOOL OWHasScreenRecording(void);

// Registers menubar.items / item_image / move / click / search / permissions.request.
void OWItemsInstall(void);

NS_ASSUME_NONNULL_END
