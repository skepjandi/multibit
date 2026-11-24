// Unit tests for ItemsLogic (pure logic, no window server). Plain asserts; exit code 1 on failure.
#import "ItemsLogic.h"

static int failures = 0;
#define CHECK(cond) do { if (!(cond)) { printf("FAIL %s:%d: %s\n", __FILE__, __LINE__, #cond); failures++; } } while (0)

static CGRect R(CGFloat x, CGFloat w) { return CGRectMake(x, 0, w, 24); }

static void testClassification(void) {
    CGRect hidden = R(900, 12), ah = R(600, 12);
    CHECK(OWClassifyFrame(R(950, 30), hidden, ah) == OWSectionVisible);
    CHECK(OWClassifyFrame(R(912, 30), hidden, ah) == OWSectionVisible);   // flush against the divider
    CHECK(OWClassifyFrame(R(700, 30), hidden, ah) == OWSectionHidden);
    CHECK(OWClassifyFrame(R(500, 30), hidden, ah) == OWSectionAlwaysHidden);
    // always-hidden section disabled: left of the hidden divider is just "hidden"
    CHECK(OWClassifyFrame(R(500, 30), hidden, CGRectZero) == OWSectionHidden);
    // no hidden divider at all: everything visible
    CHECK(OWClassifyFrame(R(100, 30), CGRectZero, CGRectZero) == OWSectionVisible);
    // collapsed: dividers are huge windows ending at their right edge, items sit left of minX off-screen
    CGRect bigHidden = R(-9000, 10012), bigAH = R(-20000, 10012);
    CHECK(OWClassifyFrame(R(-9500, 30), bigHidden, bigAH) == OWSectionHidden);
    CHECK(OWClassifyFrame(R(-25000, 30), bigHidden, bigAH) == OWSectionAlwaysHidden);
    CHECK(OWClassifyFrame(R(1100, 30), bigHidden, bigAH) == OWSectionVisible);
    CHECK(OWSideOfDivider(R(0, 10), R(0, 100)) == -1);   // inside the divider: compare centres
    CHECK(OWSideOfDivider(R(60, 10), R(0, 100)) == 1);
}

static void testIds(void) {
    pid_t pid = 0;
    CGWindowID w = 0;
    CHECK([OWMakeItemId(611, 1339) isEqualToString:@"611:1339"]);
    CHECK(OWParseItemId(@"611:1339", &pid, &w) && pid == 611 && w == 1339);
    CHECK(OWParseItemId(@"1:4294967295", &pid, &w) && w == 4294967295u);
    CHECK(OWParseItemId(@"1:2", NULL, NULL));
    for (NSString *bad in @[@"", @"611", @"a:1", @"1:b", @"1:2:3", @"0:5", @"1:0", @"-3:4", @"1:99999999999", @"1: 2", @"1:2x"]) {
        CHECK(!OWParseItemId(bad, &pid, &w));
    }
}

static void testSearch(void) {
    CHECK(OWItemMatchesQuery(@"Maccy", @"", @"org.p0deje.Maccy", @"maccy"));
    CHECK(OWItemMatchesQuery(@"Maccy", @"", @"org.p0deje.Maccy", @"P0DEJE"));      // bundle id
    CHECK(OWItemMatchesQuery(@"Control Centre", @"Wi-Fi", @"com.apple.controlcenter", @"wi-f"));
    CHECK(OWItemMatchesQuery(@"Café", @"", nil, @"cafe"));                          // diacritic insensitive
    CHECK(OWItemMatchesQuery(@"A", @"B", nil, @"   "));                             // blank matches all
    CHECK(!OWItemMatchesQuery(@"Maccy", @"", @"org.p0deje.Maccy", @"clock"));
    CHECK(!OWItemMatchesQuery(@"Maccy", @"", nil, @"zzz"));
}

static void testMovable(void) {
    CHECK(OWItemIsMovable(@"com.apple.controlcenter", @"WiFi"));
    CHECK(OWItemIsMovable(@"com.apple.controlcenter", @"Battery"));
    CHECK(!OWItemIsMovable(@"com.apple.controlcenter", @"Clock"));
    CHECK(!OWItemIsMovable(@"com.apple.controlcenter", @"BentoBox-0"));
    CHECK(!OWItemIsMovable(@"com.apple.notificationcenterui", nil));
    CHECK(OWItemIsMovable(@"org.p0deje.Maccy", @"Item-0"));
    CHECK(OWItemIsMovable(nil, nil));
}

static void testGeometry(void) {
    NSArray *displays = @[[NSValue valueWithRect:CGRectMake(0, 0, 1512, 982)],
                          [NSValue valueWithRect:CGRectMake(1512, -200, 1920, 1080)]];
    CHECK(OWLooksLikeStatusItem(CGRectMake(769, -33, 60, 33), NO, @"x", displays));      // auto-hidden bar
    CHECK(OWLooksLikeStatusItem(CGRectMake(769, 0, 60, 24), NO, nil, displays));
    CHECK(OWLooksLikeStatusItem(CGRectMake(-9000, 0, 10012, 24), NO, nil, displays));     // collapsed divider
    CHECK(!OWLooksLikeStatusItem(CGRectMake(413, 182, 450, 800), NO, nil, displays));     // popup window
    CHECK(!OWLooksLikeStatusItem(CGRectMake(0, 0, 1512, 24), YES, nil, displays));        // our overlay
    CHECK(OWLooksLikeStatusItem(CGRectMake(0, 0, 1512, 24), YES, @"named", displays));
    CHECK(OWLooksLikeStatusItem(CGRectMake(2000, -200, 40, 24), NO, nil, displays));      // second display bar
    CHECK(OWDisplayIndexForFrame(CGRectMake(769, -33, 60, 33), displays) == 0);
    CHECK(OWDisplayIndexForFrame(CGRectMake(2000, -200, 40, 24), displays) == 1);
    CHECK(OWDisplayIndexForFrame(CGRectMake(-500, 0, 40, 24), displays) == 0);             // pushed off the left edge
    CHECK(OWDisplayIndexForFrame(CGRectMake(5000, 0, 40, 24), displays) == 0);
    CHECK(OWFrameOnScreen(CGRectMake(769, -33, 60, 33), displays));
    CHECK(!OWFrameOnScreen(CGRectMake(-500, 0, 40, 24), displays));
    CHECK(OWAXFrameMatchesWindow(CGRectMake(776, -28, 46, 24), CGRectMake(769, -33, 60, 33)));
    CHECK(!OWAXFrameMatchesWindow(CGRectMake(716, -28, 46, 24), CGRectMake(769, -33, 60, 33)));
}

static void testNotch(void) {
    CGRect d = CGRectMake(0, 0, 1512, 982);
    CHECK(OWHiddenByNotch(CGRectMake(776, 0, 46, 24), d, 848));
    CHECK(!OWHiddenByNotch(CGRectMake(900, 0, 46, 24), d, 848));
    CHECK(!OWHiddenByNotch(CGRectMake(776, 0, 46, 24), d, NAN));
    CHECK(!OWHiddenByNotch(CGRectMake(-500, 0, 46, 24), d, 848));   // off-screen by a divider, not by the notch
}

static void testMoveTarget(void) {
    CGRect hidden = R(900, 12), ah = R(600, 12), b = R(700, 30), a = R(750, 30);
    CGFloat x = 0;
    NSString *err = nil;
    CHECK(OWMoveTargetX(OWSectionVisible, hidden, ah, NULL, NULL, &x, &err) && x > 912);
    CHECK(OWMoveTargetX(OWSectionHidden, hidden, ah, NULL, NULL, &x, &err) && x < 900 && x > 612);
    CHECK(OWMoveTargetX(OWSectionAlwaysHidden, hidden, ah, NULL, NULL, &x, &err) && x < 600);
    CHECK(OWMoveTargetX(OWSectionHidden, hidden, ah, &b, NULL, &x, &err) && x > 700 && x < 715);
    CHECK(OWMoveTargetX(OWSectionHidden, hidden, ah, NULL, &a, &x, &err) && x < 780 && x > 765);
    CHECK(!OWMoveTargetX(OWSectionAlwaysHidden, hidden, CGRectZero, NULL, NULL, &x, &err) && [err containsString:@"always hidden"]);
    CHECK(!OWMoveTargetX(OWSectionHidden, CGRectZero, CGRectZero, NULL, NULL, &x, &err) && [err containsString:@"hidden section"]);
}

int main(void) {
    @autoreleasepool {
        testClassification();
        testIds();
        testSearch();
        testMovable();
        testGeometry();
        testNotch();
        testMoveTarget();
    }
    printf(failures ? "%d FAILURES\n" : "all items logic tests passed\n", failures);
    return failures ? 1 : 0;
}
