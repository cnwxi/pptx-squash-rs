#import <AVFoundation/AVFoundation.h>
#import <ImageIO/ImageIO.h>

// Synchronous bridge for the Rust CLI. All objects are scoped to this call.
int pptx_frame(const char *source, const char *destination) {
    @autoreleasepool {
        NSURL *input = [NSURL fileURLWithFileSystemRepresentation:source isDirectory:NO relativeToURL:nil];
        NSURL *output = [NSURL fileURLWithFileSystemRepresentation:destination isDirectory:NO relativeToURL:nil];
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:input options:nil];
        AVAssetImageGenerator *generator = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
        generator.appliesPreferredTrackTransform = YES;
        generator.requestedTimeToleranceBefore = kCMTimeZero;
        generator.requestedTimeToleranceAfter = kCMTimeZero;
        // Use the synchronous API for compatibility with earlier macOS releases.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        CGImageRef frame = [generator copyCGImageAtTime:kCMTimeZero actualTime:NULL error:NULL];
#pragma clang diagnostic pop
        if (!frame) return 0;
        CGImageDestinationRef dest = CGImageDestinationCreateWithURL(
            (__bridge CFURLRef)output, CFSTR("public.jpeg"), 1, NULL);
        if (dest) {
            NSDictionary *options = @{(__bridge NSString *)kCGImageDestinationLossyCompressionQuality: @0.88};
            CGImageDestinationAddImage(dest, frame, (__bridge CFDictionaryRef)options);
        }
        CGImageRelease(frame);
        if (!dest) return 0;
        int ok = CGImageDestinationFinalize(dest);
        CFRelease(dest);
        return ok;
    }
}
