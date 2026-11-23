#pragma once
#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

// A method handler. Always invoked on the MAIN thread (AppKit). Return any JSON-serialisable
// object (NSDictionary, NSArray, NSNumber, NSString, NSNull). On failure return nil and set
// *error to a short human-readable message (it becomes the protocol `error` string).
typedef id _Nullable (^OWHandler)(NSDictionary *params, NSString *_Nullable *_Nonnull error);

// Register `method` (for example @"menubar.show"). Call from the owning module's installer
// (see main.mm). Registering the same name twice is a programming error.
void OWRegister(NSString *method, OWHandler handler);

// Looks a handler up; used by Server.mm.
OWHandler _Nullable OWLookup(NSString *method);

NS_ASSUME_NONNULL_END
