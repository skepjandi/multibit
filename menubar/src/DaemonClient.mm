#import "DaemonClient.h"
#include <errno.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/un.h>
#include <unistd.h>

static const time_t kTimeoutSecs = 3;
static const NSUInteger kMaxReply = 8 << 20;

static NSString *DaemonSocketPath(void) {
    const char *dir = getenv("XDG_RUNTIME_DIR");
    if (!dir || !*dir) dir = getenv("TMPDIR");
    if (!dir || !*dir) dir = "/tmp";
    NSString *base = [NSString stringWithUTF8String:dir];
    while (base.length > 1 && [base hasSuffix:@"/"]) base = [base substringToIndex:base.length - 1];
    return [base stringByAppendingString:@"/multibit/multibit.sock"];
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

id OWDaemonCall(NSString *method, NSDictionary *params, NSString **error) {
    NSString *path = DaemonSocketPath();
    struct sockaddr_un addr = {};
    addr.sun_family = AF_UNIX;
    if (strlcpy(addr.sun_path, path.fileSystemRepresentation, sizeof addr.sun_path) >= sizeof addr.sun_path) {
        *error = @"daemon socket path too long";
        return nil;
    }
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) { *error = @"cannot create socket"; return nil; }
    struct timeval tv = {kTimeoutSecs, 0};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
    int one = 1;
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof one);
    if (connect(fd, (struct sockaddr *)&addr, sizeof addr) != 0) {
        close(fd);
        *error = @"daemon is not running";
        return nil;
    }

    NSDictionary *req = @{@"id": @1, @"method": method, @"params": params ?: @{}};
    NSMutableData *line = [[NSJSONSerialization dataWithJSONObject:req options:0 error:nil] mutableCopy];
    [line appendBytes:"\n" length:1];
    if (!WriteAll(fd, line)) { close(fd); *error = @"cannot reach the daemon"; return nil; }

    NSMutableData *buf = [NSMutableData data];
    uint8_t chunk[4096];
    const void *nl = NULL;
    while (!(nl = memchr(buf.bytes, '\n', buf.length))) {
        ssize_t n = read(fd, chunk, sizeof chunk);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0 || buf.length > kMaxReply) {
            BOOL timedOut = n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK);
            close(fd);
            *error = timedOut ? @"daemon did not answer in time" : @"daemon closed the connection";
            return nil;
        }
        [buf appendBytes:chunk length:(NSUInteger)n];
    }
    close(fd);

    NSData *json = [buf subdataWithRange:NSMakeRange(0, (NSUInteger)((const uint8_t *)nl - (const uint8_t *)buf.bytes))];
    NSDictionary *resp = [NSJSONSerialization JSONObjectWithData:json options:0 error:nil];
    if (![resp isKindOfClass:NSDictionary.class]) { *error = @"invalid reply from the daemon"; return nil; }
    NSString *err = resp[@"error"];
    if ([err isKindOfClass:NSString.class]) { *error = err; return nil; }
    return resp[@"result"] ?: NSNull.null;
}
