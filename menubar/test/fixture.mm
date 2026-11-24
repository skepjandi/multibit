// Test fixture (not shipped): an accessory app owning N text status items FX1..FXN. It counts the
// clicks each item receives and logs them to stdout and to $OW_FIXTURE_LOG, so menu bar tests
// never have to click or move anything that is not ours.
// Usage: ow-fixture [N]   (env: OW_FIXTURE_LOG=<file>, OW_FIXTURE_LIFETIME=<seconds>)
#import <Cocoa/Cocoa.h>

@interface FixtureDelegate : NSObject <NSApplicationDelegate>
@property (nonatomic) NSInteger count;
@property (nonatomic, strong) NSMutableArray<NSStatusItem *> *items;
@property (nonatomic, strong) NSMutableDictionary<NSString *, NSNumber *> *clicks;
@end

static void FixtureLog(NSString *line) {
    printf("%s\n", line.UTF8String);
    fflush(stdout);
    const char *path = getenv("OW_FIXTURE_LOG");
    if (!path) return;
    FILE *f = fopen(path, "a");
    if (!f) return;
    fprintf(f, "%s\n", line.UTF8String);
    fclose(f);
}

@implementation FixtureDelegate
- (void)applicationDidFinishLaunching:(NSNotification *)n {
    self.items = [NSMutableArray array];
    self.clicks = [NSMutableDictionary dictionary];
    for (NSInteger i = 1; i <= self.count; i++) {
        NSString *title = [NSString stringWithFormat:@"FX%ld", (long)i];
        NSStatusItem *item = [NSStatusBar.systemStatusBar statusItemWithLength:44];
        item.autosaveName = [@"ow-fixture-" stringByAppendingString:title];
        item.button.title = title;
        item.button.target = self;
        item.button.action = @selector(clicked:);
        [item.button sendActionOn:NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp];
        [self.items addObject:item];
    }
    FixtureLog([NSString stringWithFormat:@"ready pid=%d items=%ld", getpid(), (long)self.count]);
    const char *life = getenv("OW_FIXTURE_LIFETIME");
    if (life) {
        [NSTimer scheduledTimerWithTimeInterval:atof(life) repeats:NO block:^(NSTimer *t) { [NSApp terminate:nil]; }];
    }
}
- (void)clicked:(NSStatusBarButton *)sender {
    NSString *title = sender.title;
    NSInteger c = self.clicks[title].integerValue + 1;
    self.clicks[title] = @(c);
    BOOL right = NSApp.currentEvent.type == NSEventTypeRightMouseUp;
    FixtureLog([NSString stringWithFormat:@"click %@ %@ count=%ld", title, right ? @"right" : @"left", (long)c]);
}
@end

int main(int argc, const char **argv) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        FixtureDelegate *d = [FixtureDelegate new];
        d.count = argc > 1 ? MAX(1, atoi(argv[1])) : 4;
        app.delegate = d;
        [app run];
    }
    return 0;
}
