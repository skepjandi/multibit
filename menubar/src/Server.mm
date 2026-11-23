// STUB (NativeCore replaces): registry only; no socket yet.
#import "Server.h"
#import "Registry.h"

static NSMutableDictionary<NSString *, OWHandler> *Handlers(void) {
    static NSMutableDictionary *h;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ h = [NSMutableDictionary dictionary]; });
    return h;
}
void OWRegister(NSString *method, OWHandler handler) {
    NSCAssert(Handlers()[method] == nil, @"duplicate method %@", method);
    Handlers()[method] = [handler copy];
}
OWHandler OWLookup(NSString *method) { return Handlers()[method]; }
void OWServerStart(void) {}
