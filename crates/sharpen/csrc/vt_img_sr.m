// VideoToolbox 4x AI image super-resolution (VTSuperResolutionScalerConfiguration, macOS 26+ / iOS 26+).
// Uses runtime OS version + NSClassFromString lookup (no @available / no strong VT 26 class links)
// so binaries built for macOS 11 / iOS 16 link without clang_rt and run safely on older OS versions.

#import <Foundation/Foundation.h>
#import <CoreVideo/CoreVideo.h>
#import <CoreMedia/CoreMedia.h>
#import <VideoToolbox/VideoToolbox.h>
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

#if !TARGET_OS_SIMULATOR && (defined(__MAC_26_0) || defined(__IPHONE_26_0))

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"

static BOOL holo_img_os_26_or_later(void) {
    NSOperatingSystemVersion minVer = { 26, 0, 0 };
    return [[NSProcessInfo processInfo] isOperatingSystemAtLeastVersion:minVer];
}

static void copy_err(char *buf, size_t len, const char *msg) {
    if (!buf || len == 0) return;
    if (!msg) msg = "unknown error";
    snprintf(buf, len, "%s", msg);
}

@interface HoloVtImgSrSession : NSObject
@property (nonatomic, strong) id processor;
@property (nonatomic, assign) CVPixelBufferRef srcPB;
@property (nonatomic, assign) CVPixelBufferRef dstPB;
@property (nonatomic, assign) uint32_t tile;
@end

@implementation HoloVtImgSrSession
- (void)cleanup {
    if (self.processor && holo_img_os_26_or_later()) {
        [(VTFrameProcessor *)self.processor endSession];
        self.processor = nil;
    }
    if (self.srcPB) { CFRelease(self.srcPB); self.srcPB = NULL; }
    if (self.dstPB) { CFRelease(self.dstPB); self.dstPB = NULL; }
}
- (void)dealloc {
    [self cleanup];
}
@end

int apple_vt_img_sr_supported(void) {
    @autoreleasepool {
        if (!holo_img_os_26_or_later()) return 0;
        Class cfgCls = NSClassFromString(@"VTSuperResolutionScalerConfiguration");
        Class procCls = NSClassFromString(@"VTFrameProcessor");
        if (!cfgCls || !procCls) return 0;
        return [cfgCls isSupported] ? 1 : 0;
    }
}

void *apple_vt_img_sr_create(uint32_t tile, char *err_buf, size_t err_len) {
    if (tile == 0) {
        copy_err(err_buf, err_len, "tile size must be positive");
        return NULL;
    }
    @autoreleasepool {
        if (!holo_img_os_26_or_later()) {
            copy_err(err_buf, err_len, "requires macOS 26 or iOS 26");
            return NULL;
        }
        Class cfgCls = NSClassFromString(@"VTSuperResolutionScalerConfiguration");
        Class procCls = NSClassFromString(@"VTFrameProcessor");
        if (!cfgCls || !procCls || ![cfgCls isSupported]) {
            copy_err(err_buf, err_len, "Apple AI super-resolution is not supported on this device");
            return NULL;
        }

        VTSuperResolutionScalerConfiguration *cfg = [[cfgCls alloc]
            initWithFrameWidth:(NSInteger)tile
                   frameHeight:(NSInteger)tile
                   scaleFactor:4
                     inputType:VTSuperResolutionScalerConfigurationInputTypeImage
            usePrecomputedFlow:NO
         qualityPrioritization:VTSuperResolutionScalerConfigurationQualityPrioritizationNormal
                      revision:VTSuperResolutionScalerConfigurationRevision1];
        if (!cfg) {
            copy_err(err_buf, err_len, "couldn't configure Apple AI super-resolution");
            return NULL;
        }

        if (cfg.configurationModelStatus != VTSuperResolutionScalerConfigurationModelStatusReady) {
            dispatch_semaphore_t sem = dispatch_semaphore_create(0);
            __block NSError *dlErr = nil;
            [cfg downloadConfigurationModelWithCompletionHandler:^(NSError * _Nullable error) {
                dlErr = error;
                dispatch_semaphore_signal(sem);
            }];
            dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, 120LL * NSEC_PER_SEC);
            if (dispatch_semaphore_wait(sem, deadline) != 0) {
                copy_err(err_buf, err_len, "timed out downloading Apple AI model");
                return NULL;
            }
            if (dlErr) {
                copy_err(err_buf, err_len, dlErr.localizedDescription.UTF8String);
                return NULL;
            }
            if (cfg.configurationModelStatus != VTSuperResolutionScalerConfigurationModelStatusReady) {
                copy_err(err_buf, err_len, "Apple AI model is not ready");
                return NULL;
            }
        }

        VTFrameProcessor *proc = [[procCls alloc] init];
        NSError *err = nil;
        if (![proc startSessionWithConfiguration:cfg error:&err]) {
            copy_err(err_buf, err_len, err ? err.localizedDescription.UTF8String : "startSession failed");
            return NULL;
        }

        CVPixelBufferRef srcPB = NULL, dstPB = NULL;
        CVReturn r1 = CVPixelBufferCreate(NULL, tile, tile, kCVPixelFormatType_64RGBAHalf,
                                          (__bridge CFDictionaryRef)cfg.sourcePixelBufferAttributes, &srcPB);
        CVReturn r2 = CVPixelBufferCreate(NULL, tile * 4, tile * 4, kCVPixelFormatType_64RGBAHalf,
                                          (__bridge CFDictionaryRef)cfg.destinationPixelBufferAttributes, &dstPB);
        if (r1 != kCVReturnSuccess || r2 != kCVReturnSuccess || !srcPB || !dstPB) {
            if (srcPB) CFRelease(srcPB);
            if (dstPB) CFRelease(dstPB);
            [proc endSession];
            copy_err(err_buf, err_len, "couldn't allocate pixel buffers");
            return NULL;
        }

        HoloVtImgSrSession *sess = [[HoloVtImgSrSession alloc] init];
        sess.processor = proc;
        sess.srcPB = srcPB;
        sess.dstPB = dstPB;
        sess.tile = tile;
        return (void *)CFBridgingRetain(sess);
    }
}

int apple_vt_img_sr_run_tile(void *handle, const uint8_t *rgba_in, uint32_t tw, uint32_t th, uint8_t *rgba_out, char *err_buf, size_t err_len) {
    if (!handle || !rgba_in || !rgba_out || tw == 0 || th == 0) {
        copy_err(err_buf, err_len, "invalid arguments");
        return 0;
    }
    @autoreleasepool {
        if (!holo_img_os_26_or_later()) {
            copy_err(err_buf, err_len, "requires macOS 26 or iOS 26");
            return 0;
        }
        Class frameCls = NSClassFromString(@"VTFrameProcessorFrame");
        Class paramCls = NSClassFromString(@"VTSuperResolutionScalerParameters");
        if (!frameCls || !paramCls) {
            copy_err(err_buf, err_len, "VideoToolbox frame classes missing");
            return 0;
        }

        HoloVtImgSrSession *sess = (__bridge HoloVtImgSrSession *)handle;
        uint32_t tile = sess.tile;
        if (tw > tile || th > tile) {
            copy_err(err_buf, err_len, "tile exceeds session size");
            return 0;
        }

        CVPixelBufferLockBaseAddress(sess.srcPB, 0);
        __fp16 *sp = (__fp16 *)CVPixelBufferGetBaseAddress(sess.srcPB);
        size_t sstride = CVPixelBufferGetBytesPerRow(sess.srcPB) / sizeof(__fp16);
        for (uint32_t y = 0; y < tile; y++) {
            uint32_t sy = y < th ? y : (th - 1);
            const uint8_t *row_in = rgba_in + (size_t)sy * tw * 4;
            __fp16 *row_out = sp + (size_t)y * sstride;
            for (uint32_t x = 0; x < tile; x++) {
                uint32_t sx = x < tw ? x : (tw - 1);
                const uint8_t *px = row_in + (size_t)sx * 4;
                row_out[x * 4 + 0] = (__fp16)(px[0] / 255.0f);
                row_out[x * 4 + 1] = (__fp16)(px[1] / 255.0f);
                row_out[x * 4 + 2] = (__fp16)(px[2] / 255.0f);
                row_out[x * 4 + 3] = (__fp16)1.0f;
            }
        }
        CVPixelBufferUnlockBaseAddress(sess.srcPB, 0);

        VTFrameProcessorFrame *sf = [[frameCls alloc] initWithBuffer:sess.srcPB presentationTimeStamp:kCMTimeInvalid];
        VTFrameProcessorFrame *df = [[frameCls alloc] initWithBuffer:sess.dstPB presentationTimeStamp:kCMTimeInvalid];
        VTSuperResolutionScalerParameters *params = [[paramCls alloc]
            initWithSourceFrame:sf
                  previousFrame:nil
            previousOutputFrame:nil
                    opticalFlow:nil
                 submissionMode:VTSuperResolutionScalerParametersSubmissionModeRandom
               destinationFrame:df];

        NSError *err = nil;
        if (![(VTFrameProcessor *)sess.processor processWithParameters:params error:&err]) {
            copy_err(err_buf, err_len, err ? err.localizedDescription.UTF8String : "processWithParameters failed");
            return 0;
        }

        uint32_t ow = tw * 4;
        uint32_t oh = th * 4;
        CVPixelBufferLockBaseAddress(sess.dstPB, kCVPixelBufferLock_ReadOnly);
        const __fp16 *dp = (const __fp16 *)CVPixelBufferGetBaseAddress(sess.dstPB);
        size_t dstride = CVPixelBufferGetBytesPerRow(sess.dstPB) / sizeof(__fp16);
        for (uint32_t y = 0; y < oh; y++) {
            const __fp16 *src_row = dp + (size_t)y * dstride;
            uint8_t *dst_row = rgba_out + (size_t)y * ow * 4;
            for (uint32_t x = 0; x < ow; x++) {
                float r = (float)src_row[x * 4 + 0];
                float g = (float)src_row[x * 4 + 1];
                float b = (float)src_row[x * 4 + 2];
                dst_row[x * 4 + 0] = (uint8_t)lroundf(fminf(fmaxf(r, 0.0f), 1.0f) * 255.0f);
                dst_row[x * 4 + 1] = (uint8_t)lroundf(fminf(fmaxf(g, 0.0f), 1.0f) * 255.0f);
                dst_row[x * 4 + 2] = (uint8_t)lroundf(fminf(fmaxf(b, 0.0f), 1.0f) * 255.0f);
                dst_row[x * 4 + 3] = 255;
            }
        }
        CVPixelBufferUnlockBaseAddress(sess.dstPB, kCVPixelBufferLock_ReadOnly);
        return 1;
    }
}

void apple_vt_img_sr_destroy(void *handle) {
    if (!handle) return;
    @autoreleasepool {
        HoloVtImgSrSession *sess = (HoloVtImgSrSession *)CFBridgingRelease(handle);
        [sess cleanup];
    }
}

#pragma clang diagnostic pop

#else

int apple_vt_img_sr_supported(void) { return 0; }
void *apple_vt_img_sr_create(uint32_t tile, char *err_buf, size_t err_len) {
    (void)tile;
    if (err_buf && err_len > 0) snprintf(err_buf, err_len, "Apple AI super-resolution unavailable");
    return NULL;
}
int apple_vt_img_sr_run_tile(void *handle, const uint8_t *rgba_in, uint32_t tw, uint32_t th, uint8_t *rgba_out, char *err_buf, size_t err_len) {
    (void)handle; (void)rgba_in; (void)tw; (void)th; (void)rgba_out;
    if (err_buf && err_len > 0) snprintf(err_buf, err_len, "Apple AI super-resolution unavailable");
    return 0;
}
void apple_vt_img_sr_destroy(void *handle) { (void)handle; }

#endif
