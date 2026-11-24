// Lists the menu bar manager's control status-item windows: "layer x y w h name".
// On macOS 26 status item windows are owned by Control Centre (not the app) but carry the
// item's autosaveName as window name, so we match on the "openwindow.menubar." prefix.
// cc test/windows.c -framework CoreGraphics -framework CoreFoundation -o windows ; windows
#include <CoreGraphics/CoreGraphics.h>
#include <stdio.h>
#include <string.h>

int main(void) {
    CFArrayRef list = CGWindowListCopyWindowInfo(kCGWindowListOptionAll, kCGNullWindowID);
    for (CFIndex i = 0; list && i < CFArrayGetCount(list); i++) {
        CFDictionaryRef w = CFArrayGetValueAtIndex(list, i);
        CFStringRef nameRef = CFDictionaryGetValue(w, kCGWindowName);
        char name[200] = "";
        if (!nameRef || !CFStringGetCString(nameRef, name, sizeof name, kCFStringEncodingUTF8)) continue;
        if (strncmp(name, "openwindow.menubar.", 19) != 0) continue;
        int layer = 0;
        CFNumberGetValue(CFDictionaryGetValue(w, kCGWindowLayer), kCFNumberIntType, &layer);
        CGRect r = CGRectZero;
        CGRectMakeWithDictionaryRepresentation(CFDictionaryGetValue(w, kCGWindowBounds), &r);
        printf("%d %.0f %.0f %.0f %.0f %s\n", layer, r.origin.x, r.origin.y, r.size.width, r.size.height, name);
    }
    return 0;
}
