#import "ClipboardLogic.h"

NSString *OWClipboardPreviewLine(NSString *text) {
    static NSRegularExpression *ws;
    static dispatch_once_t once;
    dispatch_once(&once, ^{ ws = [NSRegularExpression regularExpressionWithPattern:@"\\s+" options:0 error:nil]; });
    NSString *one = [ws stringByReplacingMatchesInString:text options:0 range:NSMakeRange(0, text.length)
                                            withTemplate:@" "];
    return [one stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
}

NSInteger OWClipboardQuickRow(NSString *characters) {
    if (characters.length != 1) return -1;
    unichar c = [characters characterAtIndex:0];
    return c >= '1' && c <= '9' ? (NSInteger)(c - '1') : -1;
}
