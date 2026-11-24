#import <Cocoa/Cocoa.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <unistd.h>
#import "IceBar.h"
#import "Items.h"
#import "LoginItem.h"
#import "Registry.h"
#import "Sections.h"
#import "Server.h"
#import "Settings.h"

// ---- registry ---------------------------------------------------------------------------

static NSMutableDictionary<NSString *, OWHandler> *Handlers(void) {
    static NSMutableDictionary *h;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ h = [NSMutableDictionary dictionary]; });
    return h;
}

void OWRegister(NSString *method, OWHandler handler) {
    NSCAssert(Handlers()[method] == nil, @"duplicate method %@", method);
    @synchronized(Handlers()) { Handlers()[method] = [handler copy]; }
}

OWHandler OWLookup(NSString *method) {
    @synchronized(Handlers()) { return Handlers()[method]; }
}

// ---- socket -----------------------------------------------------------------------------

static int gListenFD = -1;
static char gPath[sizeof(((struct sockaddr_un *)0)->sun_path)];

const char *OWServerSocketPath(void) {
    if (gPath[0]) return gPath;
    const char *env = getenv("OPENWINDOW_MENUBAR_SOCKET");
    if (env && *env) {
        snprintf(gPath, sizeof gPath, "%s", env);
        return gPath;
    }
    const char *dir = getenv("XDG_RUNTIME_DIR");
    if (!dir) dir = getenv("TMPDIR");
    if (!dir) dir = "/tmp";
    size_t n = strlen(dir);
    while (n > 1 && dir[n - 1] == '/') n--;
    snprintf(gPath, sizeof gPath, "%.*s/openwindow/menubar.sock", (int)n, dir);
    return gPath;
}

static void Die(const char *what) {
    fprintf(stderr, "openwindow-menubar: %s (%s): %s\n", what, OWServerSocketPath(), strerror(errno));
    exit(1);
}

static void MakeParentDir(void) {
    NSString *dir = [[NSString stringWithUTF8String:OWServerSocketPath()] stringByDeletingLastPathComponent];
    if (mkdir(dir.fileSystemRepresentation, 0700) != 0 && errno != EEXIST) Die("cannot create socket directory");
}

static struct sockaddr_un Address(void) {
    struct sockaddr_un a = {};
    a.sun_family = AF_UNIX;
    strlcpy(a.sun_path, OWServerSocketPath(), sizeof a.sun_path);
    return a;
}

static BOOL AnotherHelperAnswers(void) {
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return NO;
    struct sockaddr_un a = Address();
    BOOL alive = connect(fd, (struct sockaddr *)&a, sizeof a) == 0;
    close(fd);
    return alive;
}

static void CleanupSocket(void) {
    if (gListenFD >= 0) { close(gListenFD); gListenFD = -1; }
    if (gPath[0]) unlink(gPath);
}

void OWServerPrepare(void) {
    if (strlen(OWServerSocketPath()) >= sizeof(((struct sockaddr_un *)0)->sun_path) - 1) {
        fprintf(stderr, "openwindow-menubar: socket path too long: %s\n", OWServerSocketPath());
        exit(1);
    }
    MakeParentDir();
    if (AnotherHelperAnswers()) {
        fprintf(stderr, "openwindow-menubar: another helper is already running on %s\n", OWServerSocketPath());
        exit(1);
    }
    unlink(OWServerSocketPath());
    gListenFD = socket(AF_UNIX, SOCK_STREAM, 0);
    if (gListenFD < 0) Die("socket failed");
    struct sockaddr_un a = Address();
    if (bind(gListenFD, (struct sockaddr *)&a, sizeof a) != 0) Die("cannot bind");
    chmod(OWServerSocketPath(), 0600);
    if (listen(gListenFD, 16) != 0) Die("cannot listen");
}

// ---- request handling -------------------------------------------------------------------

static NSData *ErrorLine(id reqId, NSString *message) {
    NSDictionary *d = @{@"id": reqId ?: @0, @"error": message};
    NSMutableData *out = [[NSJSONSerialization dataWithJSONObject:d options:NSJSONWritingWithoutEscapingSlashes error:nil] mutableCopy];
    [out appendBytes:"\n" length:1];
    return out;
}

static NSData *HandleLine(NSData *line) {
    NSError *e = nil;
    id obj = [NSJSONSerialization JSONObjectWithData:line options:0 error:&e];
    if (!obj) return ErrorLine(nil, [NSString stringWithFormat:@"invalid request: %@", e.localizedDescription]);
    if (![obj isKindOfClass:NSDictionary.class]) return ErrorLine(nil, @"invalid request: expected a JSON object");
    id reqId = obj[@"id"];
    if (![reqId isKindOfClass:NSNumber.class] && ![reqId isKindOfClass:NSString.class]) reqId = nil;
    NSString *method = obj[@"method"];
    if (![method isKindOfClass:NSString.class]) return ErrorLine(reqId, @"invalid request: missing method");
    id params = obj[@"params"];
    if (!params || params == NSNull.null) params = @{};
    if (![params isKindOfClass:NSDictionary.class]) return ErrorLine(reqId, @"invalid request: params must be an object");
    OWHandler handler = OWLookup(method);
    if (!handler) return ErrorLine(reqId, [NSString stringWithFormat:@"unknown method: %@", method]);

    __block id result = nil;
    __block NSString *error = nil;
    void (^run)(void) = ^{
        @try {
            NSString *err = nil;
            result = handler(params, &err);
            error = err;
        } @catch (NSException *ex) {
            error = [NSString stringWithFormat:@"internal error: %@", ex.reason ?: ex.name];
        }
    };
    if ([NSThread isMainThread]) run(); else dispatch_sync(dispatch_get_main_queue(), run);

    NSDictionary *resp;
    if (error) resp = @{@"id": reqId ?: @0, @"error": error};
    else resp = @{@"id": reqId ?: @0, @"result": result ?: NSNull.null};
    if (![NSJSONSerialization isValidJSONObject:resp]) return ErrorLine(reqId, @"internal error: result is not serialisable");
    NSMutableData *out = [[NSJSONSerialization dataWithJSONObject:resp options:NSJSONWritingWithoutEscapingSlashes error:nil] mutableCopy];
    [out appendBytes:"\n" length:1];
    return out;
}

static BOOL WriteAll(int fd, NSData *d) {
    const uint8_t *p = (const uint8_t *)d.bytes;
    size_t left = d.length;
    while (left) {
        ssize_t n = write(fd, p, left);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return NO;
        p += n;
        left -= (size_t)n;
    }
    return YES;
}

static const NSUInteger kMaxLine = 1 << 20;

static void Serve(int fd) {
    int one = 1;
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof one);
    NSMutableData *buf = [NSMutableData data];
    uint8_t chunk[4096];
    for (;;) {
        ssize_t n = read(fd, chunk, sizeof chunk);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        [buf appendBytes:chunk length:(NSUInteger)n];
        for (;;) {
            const uint8_t *b = (const uint8_t *)buf.bytes;
            const void *nl = memchr(b, '\n', buf.length);
            if (!nl) break;
            NSUInteger len = (NSUInteger)((const uint8_t *)nl - b);
            NSData *line = [buf subdataWithRange:NSMakeRange(0, len)];
            [buf replaceBytesInRange:NSMakeRange(0, len + 1) withBytes:NULL length:0];
            BOOL blank = [[[NSString alloc] initWithData:line encoding:NSUTF8StringEncoding] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet].length == 0;
            if (blank) continue;
            @autoreleasepool {
                if (!WriteAll(fd, HandleLine(line))) { close(fd); return; }
            }
        }
        if (buf.length > kMaxLine) {
            WriteAll(fd, ErrorLine(nil, @"invalid request: line too long"));
            break;
        }
    }
    close(fd);
}

// ---- status -----------------------------------------------------------------------------

static NSDictionary *DisplayInfo(void) {
    NSScreen *s = NSScreen.screens.firstObject;   // the menu bar display
    if (!s) return @{@"id": @0, @"has_notch": @NO, @"menu_bar_height": @0};
    CGFloat h = NSMaxY(s.frame) - NSMaxY(s.visibleFrame);
    if (h <= 0) h = NSStatusBar.systemStatusBar.thickness;
    BOOL notch = s.safeAreaInsets.top > 0 || !NSIsEmptyRect(s.auxiliaryTopLeftArea);
    return @{@"id": s.deviceDescription[@"NSScreenNumber"] ?: @0, @"has_notch": @(notch), @"menu_bar_height": @(h)};
}

static NSDictionary *Status(void) {
    return @{
        @"supported": @YES,
        @"running": @YES,
        @"version": @OW_MENUBAR_VERSION,
        @"pid": @(getpid()),
        @"permissions": @{@"accessibility": @(OWHasAccessibility()), @"screen_recording": @(OWHasScreenRecording())},
        @"sections": @{@"hidden": @{@"expanded": @(OWSectionIsExpanded(OWSectionHidden))},
                       @"always_hidden": @{@"expanded": @(OWSectionIsExpanded(OWSectionAlwaysHidden))}},
        @"display": DisplayInfo(),
        @"bar_visible": @(OWBarIsVisible()),
        @"settings_error": OWSettingsLoadError() ?: NSNull.null,
        @"login_item": OWLoginItemStatus(),
    };
}

// ---- lifecycle --------------------------------------------------------------------------

static dispatch_source_t gSignalSources[2];

static void InstallSignals(void) {
    int sigs[2] = {SIGTERM, SIGINT};
    for (int i = 0; i < 2; i++) {
        signal(sigs[i], SIG_IGN);
        dispatch_source_t src = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, (uintptr_t)sigs[i], 0, dispatch_get_main_queue());
        dispatch_source_set_event_handler(src, ^{
            // terminate: runs the WillTerminate cleanup; the timer covers a stuck run loop.
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{
                OWSectionsShutdown();
                CleanupSocket();
                _exit(0);
            });
            [NSApp terminate:nil];
        });
        dispatch_resume(src);
        gSignalSources[i] = src;
    }
    [NSNotificationCenter.defaultCenter addObserverForName:NSApplicationWillTerminateNotification object:nil queue:nil
                                                usingBlock:^(NSNotification *n) {
        OWSectionsShutdown();
        CleanupSocket();
    }];
}

void OWServerStart(void) {
    OWRegister(@"menubar.status", ^id(NSDictionary *params, NSString **error) { return Status(); });
    InstallSignals();
    int fd = gListenFD;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        for (;;) {
            int c = accept(fd, NULL, NULL);
            if (c < 0) {
                if (errno == EINTR) continue;
                break;   // socket closed during shutdown
            }
            dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ Serve(c); });
        }
    });
}
