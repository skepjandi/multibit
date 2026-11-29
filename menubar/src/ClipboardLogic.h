#pragma once
#import <Foundation/Foundation.h>

// Pure helpers of the clipboard panel, unit-tested in test/unit_tests.mm.

// One-line preview: runs of whitespace (including newlines) collapse to a single space.
NSString *OWClipboardPreviewLine(NSString *text);

// Cmd+1 ... Cmd+9 select the first nine rows. Returns the row index, or -1.
NSInteger OWClipboardQuickRow(NSString *characters);
