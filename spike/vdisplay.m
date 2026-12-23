// A second display for the two-display check, through the private CoreGraphics classes Chromium's
// own tests use (virtual_display_mac_util). Spike only, never product code.
#import <Cocoa/Cocoa.h>

@interface CGVirtualDisplayMode : NSObject
- (instancetype)initWithWidth:(NSUInteger)width height:(NSUInteger)height refreshRate:(double)refreshRate;
@end
@interface CGVirtualDisplaySettings : NSObject
@property(retain, nonatomic) NSArray *modes;
@property(nonatomic) unsigned int hiDPI;
@end
@interface CGVirtualDisplayDescriptor : NSObject
@property(retain, nonatomic) NSString *name;
@property(nonatomic) unsigned int maxPixelsHigh;
@property(nonatomic) unsigned int maxPixelsWide;
@property(nonatomic) CGSize sizeInMillimeters;
@property(nonatomic) unsigned int serialNum;
@property(nonatomic) unsigned int productID;
@property(nonatomic) unsigned int vendorID;
@property(retain, nonatomic) dispatch_queue_t queue;
@end
@interface CGVirtualDisplay : NSObject
@property(readonly, nonatomic) unsigned int displayID;
- (instancetype)initWithDescriptor:(CGVirtualDisplayDescriptor *)descriptor;
- (BOOL)applySettings:(CGVirtualDisplaySettings *)settings;
@end

int main(void) {
  @autoreleasepool {
    [NSApplication sharedApplication];
    CGVirtualDisplayDescriptor *d = [[CGVirtualDisplayDescriptor alloc] init];
    d.name = @"spike";
    d.maxPixelsWide = 3840;
    d.maxPixelsHigh = 2400;
    d.sizeInMillimeters = CGSizeMake(600, 340);
    d.vendorID = 0x1234;
    d.productID = 0x5678;
    d.serialNum = 1;
    d.queue = dispatch_get_main_queue();
    CGVirtualDisplay *display = [[CGVirtualDisplay alloc] initWithDescriptor:d];
    if (!display) { printf("refused\n"); return 1; }
    CGVirtualDisplaySettings *s = [[CGVirtualDisplaySettings alloc] init];
    s.hiDPI = 1;
    s.modes = @[ [[CGVirtualDisplayMode alloc] initWithWidth:1440 height:900 refreshRate:60],
                 [[CGVirtualDisplayMode alloc] initWithWidth:2880 height:1800 refreshRate:60] ];
    if (![display applySettings:s]) { printf("settings refused\n"); return 1; }
    sleep(2);
    // to the left of the main display, so its coordinates are negative
    CGDisplayConfigRef cfg;
    if (CGBeginDisplayConfiguration(&cfg) == kCGErrorSuccess) {
      CGConfigureDisplayOrigin(cfg, display.displayID, -1440, 0);
      CGCompleteDisplayConfiguration(cfg, kCGConfigureForSession);
    }
    printf("display %u\n", display.displayID);
    fflush(stdout);
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:600]];
  }
  return 0;
}
