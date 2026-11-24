#pragma once
#import "Sections.h"
// Owner: NativeBar. The separate bar (an NSPanel under the menu bar, notch-aware) that shows the
// images of a section's items and forwards clicks to the real items. Registers menubar.bar.*.
BOOL OWBarIsVisible(void);
void OWBarShow(OWSection section);   // hidden or always_hidden; other sections are ignored
void OWBarHide(void);
// YES when settings.use_bar is on: NativeCore's menubar.show of a section should call OWBarShow
// instead of expanding the section in place.
BOOL OWBarHandlesSection(void);
void OWBarInstall(void);
