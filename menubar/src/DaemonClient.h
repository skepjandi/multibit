#pragma once
#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

// Blocking JSON-lines call to multibitd (same endpoint rule as crates/multibit-core/src/ipc.rs:
// $XDG_RUNTIME_DIR or $TMPDIR, then /multibit/multibit.sock). Returns the `result` (NSNull for a
// null result) or nil with *error set: daemon not running, timeout, or the daemon's error text.
// Main thread only in practice: the daemon answers local calls in milliseconds and never calls
// back into the helper while serving a clipboard request.
id _Nullable OWDaemonCall(NSString *method, NSDictionary *_Nullable params, NSString *_Nullable *_Nonnull error);

NS_ASSUME_NONNULL_END
