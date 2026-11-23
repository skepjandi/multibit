#pragma once
#import "Sections.h"
// Owner: NativeVisual. The separate bar (an NSPanel under the menu bar, notch-aware) that shows the
// images of a section's items and forwards clicks to the real items. Registers menubar.bar.*.
BOOL OWBarIsVisible(void);
void OWBarShow(OWSection section);
void OWBarHide(void);
void OWBarInstall(void);
