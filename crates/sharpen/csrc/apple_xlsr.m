// Native FP16 MPSGraph XLSR 4x page upscaler + Accelerate vImage SIMD resizer for macOS & iOS.
// Replaces the register-spilling FP32 WGSL compute shader (~207 ms/tile on M2, 18.2%/hr on iPhone)
// with a precompiled FP16 MPSGraphExecutable (~11-20 ms/tile, 1.5 ms compile) and hardware
// AMX/NEON vImageScale_ARGB8888 downscaling.

#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <MetalPerformanceShaders/MetalPerformanceShaders.h>
#import <MetalPerformanceShadersGraph/MetalPerformanceShadersGraph.h>
#import <Accelerate/Accelerate.h>
#include <stdint.h>
#include <string.h>

#define XLSR_TOTAL_FLOATS 28016

@interface HoloAppleXlsrSession : NSObject
@property (nonatomic, strong) id<MTLDevice> device;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) MPSGraphExecutable *exe;
@property (nonatomic, strong) id<MTLBuffer> inBuf;
@property (nonatomic, strong) id<MTLBuffer> outBuf;
@property (nonatomic, strong) MPSGraphTensorData *inTD;
@property (nonatomic, strong) MPSGraphTensorData *outTD;
@property (nonatomic, assign) uint32_t tileW;
@property (nonatomic, assign) uint32_t tileH;
@property (nonatomic, copy) NSString *deviceName;
@end

@implementation HoloAppleXlsrSession
@end

static MPSGraphTensor *holo_xlsr_conv(MPSGraph *g,
                                      MPSGraphTensor *x,
                                      const float **wp,
                                      int cout,
                                      int cinPerG,
                                      int kh,
                                      int kw,
                                      int groups,
                                      int pad,
                                      BOOL relu) {
    size_t wn = (size_t)cout * (size_t)cinPerG * (size_t)kh * (size_t)kw;
    NSMutableData *wd = [NSMutableData dataWithLength:wn * sizeof(__fp16)];
    __fp16 *wh = (__fp16 *)wd.mutableBytes;
    const float *srcW = *wp;
    for (size_t i = 0; i < wn; i++) {
        wh[i] = (__fp16)srcW[i];
    }
    *wp += wn;

    NSMutableData *bd = [NSMutableData dataWithLength:(size_t)cout * sizeof(__fp16)];
    __fp16 *bh = (__fp16 *)bd.mutableBytes;
    const float *srcB = *wp;
    for (int i = 0; i < cout; i++) {
        bh[i] = (__fp16)srcB[i];
    }
    *wp += cout;

    MPSGraphTensor *w = [g constantWithData:wd
                                      shape:@[@(cout), @(cinPerG), @(kh), @(kw)]
                                   dataType:MPSDataTypeFloat16];
    MPSGraphTensor *b = [g constantWithData:bd
                                      shape:@[@1, @(cout), @1, @1]
                                   dataType:MPSDataTypeFloat16];
    MPSGraphConvolution2DOpDescriptor *desc = [MPSGraphConvolution2DOpDescriptor
        descriptorWithStrideInX:1
                      strideInY:1
                dilationRateInX:1
                dilationRateInY:1
                         groups:groups
                    paddingLeft:pad
                   paddingRight:pad
                     paddingTop:pad
                  paddingBottom:pad
                   paddingStyle:MPSGraphPaddingStyleExplicit
                     dataLayout:MPSGraphTensorNamedDataLayoutNCHW
                  weightsLayout:MPSGraphTensorNamedDataLayoutOIHW];
    MPSGraphTensor *y = [g convolution2DWithSourceTensor:x weightsTensor:w descriptor:desc name:nil];
    y = [g additionWithPrimaryTensor:y secondaryTensor:b name:nil];
    if (relu) {
        y = [g reLUWithTensor:y name:nil];
    }
    return y;
}

void *holo_apple_xlsr_create(const float *weights,
                             size_t weight_count,
                             uint32_t tile_w,
                             uint32_t tile_h,
                             char *dev_name_out,
                             size_t dev_name_cap) {
    if (!weights || weight_count != XLSR_TOTAL_FLOATS || tile_w == 0 || tile_h == 0) {
        return NULL;
    }
    @autoreleasepool {
        id<MTLDevice> dev = MTLCreateSystemDefaultDevice();
        if (!dev) return NULL;
        id<MTLCommandQueue> q = [dev newCommandQueue];
        if (!q) return NULL;

        const float *wp = weights;
        NSInteger W = (NSInteger)tile_w;
        NSInteger H = (NSInteger)tile_h;
        NSInteger OW = W * 4;
        NSInteger OH = H * 4;

        MPSGraph *g = [[MPSGraph alloc] init];
        NSArray<NSNumber *> *inShape = @[@1, @(H), @(W), @4];
        NSArray<NSNumber *> *outShape = @[@1, @(OH), @(OW), @4];

        MPSGraphTensor *inRGBA = [g placeholderWithShape:inShape dataType:MPSDataTypeUInt8 name:@"in"];
        MPSGraphTensor *rgbU8 = [g sliceTensor:inRGBA dimension:3 start:0 length:3 name:nil];
        // NHWC [1, H, W, 3] -> NCHW [1, 3, H, W]
        MPSGraphTensor *t1 = [g transposeTensor:rgbU8 dimension:2 withDimension:3 name:nil]; // [1, H, 3, W]
        MPSGraphTensor *nchw = [g transposeTensor:t1 dimension:1 withDimension:2 name:nil];  // [1, 3, H, W]
        MPSGraphTensor *x = [g multiplicationWithPrimaryTensor:[g castTensor:nchw toType:MPSDataTypeFloat16 name:nil]
                                               secondaryTensor:[g constantWithScalar:(1.0 / 255.0) dataType:MPSDataTypeFloat16]
                                                          name:nil];

        MPSGraphTensor *res = holo_xlsr_conv(g, x, &wp, 16, 3, 3, 3, 1, 1, NO);
        MPSGraphTensor *c = holo_xlsr_conv(g, x, &wp, 32, 3, 3, 3, 1, 1, YES);
        c = holo_xlsr_conv(g, c, &wp, 32, 32, 1, 1, 1, 0, NO);
        c = holo_xlsr_conv(g, c, &wp, 32, 8, 3, 3, 4, 1, YES);
        c = holo_xlsr_conv(g, c, &wp, 32, 32, 1, 1, 1, 0, NO);
        c = holo_xlsr_conv(g, c, &wp, 32, 8, 3, 3, 4, 1, YES);
        c = holo_xlsr_conv(g, c, &wp, 32, 32, 1, 1, 1, 0, NO);
        c = holo_xlsr_conv(g, c, &wp, 32, 8, 3, 3, 4, 1, YES);
        c = holo_xlsr_conv(g, c, &wp, 32, 32, 1, 1, 1, 0, NO);
        MPSGraphTensor *cat = [g concatTensors:@[c, res] dimension:1 name:nil];
        MPSGraphTensor *t = holo_xlsr_conv(g, cat, &wp, 32, 48, 1, 1, 1, 0, YES);
        t = holo_xlsr_conv(g, t, &wp, 48, 32, 3, 3, 1, 1, NO);

        // CRD DepthToSpace (PixelShuffle 4x): [1, 3, 4, 4, H, W] -> [1, 3, H, 4, W, 4] -> [1, 3, 4H, 4W]
        MPSGraphTensor *r6 = [g reshapeTensor:t withShape:@[@1, @3, @4, @4, @(H), @(W)] name:nil];
        MPSGraphTensor *p1 = [g transposeTensor:r6 dimension:2 withDimension:4 name:nil]; // [1, 3, H, 4, 4, W]
        MPSGraphTensor *p2 = [g transposeTensor:p1 dimension:4 withDimension:5 name:nil]; // [1, 3, H, 4, W, 4]
        MPSGraphTensor *up = [g reshapeTensor:p2 withShape:@[@1, @3, @(OH), @(OW)] name:nil];
        up = [g clampWithTensor:up
                 minValueTensor:[g constantWithScalar:0.0 dataType:MPSDataTypeFloat16]
                 maxValueTensor:[g constantWithScalar:1.0 dataType:MPSDataTypeFloat16]
                           name:nil];

        // NCHW [1, 3, OH, OW] -> NHWC [1, OH, OW, 3] + opaque alpha -> UInt8 [1, OH, OW, 4]
        MPSGraphTensor *nhwc = [g transposeTensor:[g transposeTensor:up dimension:1 withDimension:2 name:nil]
                                        dimension:2
                                    withDimension:3
                                             name:nil];
        MPSGraphTensor *alpha = [g broadcastTensor:[g constantWithScalar:255.0 dataType:MPSDataTypeFloat16]
                                           toShape:@[@1, @(OH), @(OW), @1]
                                              name:nil];
        MPSGraphTensor *rgb255 = [g multiplicationWithPrimaryTensor:nhwc
                                                    secondaryTensor:[g constantWithScalar:255.0 dataType:MPSDataTypeFloat16]
                                                               name:nil];
        MPSGraphTensor *rgbaF = [g concatTensors:@[rgb255, alpha] dimension:3 name:nil];
        MPSGraphTensor *u8 = [g castTensor:[g roundWithTensor:rgbaF name:nil] toType:MPSDataTypeUInt8 name:@"out"];

        MPSGraphCompilationDescriptor *cd = [[MPSGraphCompilationDescriptor alloc] init];
        cd.optimizationLevel = MPSGraphOptimizationLevel0;
        MPSGraphShapedType *feedType = [[MPSGraphShapedType alloc] initWithShape:inShape dataType:MPSDataTypeUInt8];
        MPSGraphExecutable *exe = [g compileWithDevice:[MPSGraphDevice deviceWithMTLDevice:dev]
                                                 feeds:@{inRGBA: feedType}
                                         targetTensors:@[u8]
                                      targetOperations:nil
                                 compilationDescriptor:cd];
        if (!exe) return NULL;

        size_t inBytes = (size_t)tile_w * (size_t)tile_h * 4;
        size_t outBytes = (size_t)(tile_w * 4) * (size_t)(tile_h * 4) * 4;
        id<MTLBuffer> inBuf = [dev newBufferWithLength:inBytes options:MTLResourceStorageModeShared];
        id<MTLBuffer> outBuf = [dev newBufferWithLength:outBytes options:MTLResourceStorageModeShared];
        if (!inBuf || !outBuf) return NULL;

        HoloAppleXlsrSession *sess = [[HoloAppleXlsrSession alloc] init];
        sess.device = dev;
        sess.queue = q;
        sess.exe = exe;
        sess.inBuf = inBuf;
        sess.outBuf = outBuf;
        sess.inTD = [[MPSGraphTensorData alloc] initWithMTLBuffer:inBuf shape:inShape dataType:MPSDataTypeUInt8];
        sess.outTD = [[MPSGraphTensorData alloc] initWithMTLBuffer:outBuf shape:outShape dataType:MPSDataTypeUInt8];
        sess.tileW = tile_w;
        sess.tileH = tile_h;
        sess.deviceName = dev.name ?: @"Apple GPU";

        if (dev_name_out && dev_name_cap > 0) {
            const char * utf8 = sess.deviceName.UTF8String;
            snprintf(dev_name_out, dev_name_cap, "%s", utf8 ? utf8 : "Apple GPU");
        }
        return (void *)CFBridgingRetain(sess);
    }
}

int holo_apple_xlsr_run_tile(void *handle,
                             const uint8_t *rgba_in,
                             uint32_t tw,
                             uint32_t th,
                             uint8_t *rgba_out) {
    if (!handle || !rgba_in || !rgba_out || tw == 0 || th == 0) return 0;
    @autoreleasepool {
        HoloAppleXlsrSession *sess = (__bridge HoloAppleXlsrSession *)handle;
        uint32_t TW = sess.tileW;
        uint32_t TH = sess.tileH;
        if (tw > TW || th > TH) return 0;

        uint8_t *dstIn = (uint8_t *)sess.inBuf.contents;
        size_t inRowBytes = (size_t)tw * 4;
        size_t tileRowBytes = (size_t)TW * 4;
        if (tw == TW && th == TH) {
            memcpy(dstIn, rgba_in, (size_t)TW * (size_t)TH * 4);
        } else {
            for (uint32_t y = 0; y < TH; y++) {
                uint32_t sy = y < th ? y : (th - 1);
                const uint8_t *srcRow = rgba_in + (size_t)sy * inRowBytes;
                uint8_t *dstRow = dstIn + (size_t)y * tileRowBytes;
                memcpy(dstRow, srcRow, inRowBytes);
                if (tw < TW) {
                    const uint8_t *edgePx = srcRow + (size_t)(tw - 1) * 4;
                    for (uint32_t x = tw; x < TW; x++) {
                        memcpy(dstRow + (size_t)x * 4, edgePx, 4);
                    }
                }
            }
        }

        NSArray<MPSGraphTensorData *> *res = [sess.exe runWithMTLCommandQueue:sess.queue
                                                                  inputsArray:@[sess.inTD]
                                                                 resultsArray:@[sess.outTD]
                                                          executionDescriptor:nil];
        if (!res) return 0;

        uint32_t ow = tw * 4;
        uint32_t oh = th * 4;
        uint32_t OTW = TW * 4;
        const uint8_t *srcOut = (const uint8_t *)sess.outBuf.contents;
        if (tw == TW && th == TH) {
            memcpy(rgba_out, srcOut, (size_t)ow * (size_t)oh * 4);
        } else {
            size_t copyRow = (size_t)ow * 4;
            size_t srcStride = (size_t)OTW * 4;
            for (uint32_t y = 0; y < oh; y++) {
                memcpy(rgba_out + (size_t)y * copyRow, srcOut + (size_t)y * srcStride, copyRow);
            }
        }
        return 1;
    }
}

void holo_apple_xlsr_destroy(void *handle) {
    if (!handle) return;
    @autoreleasepool {
        CFBridgingRelease(handle);
    }
}

int holo_apple_vimage_resize(const uint8_t *src,
                             uint32_t sw,
                             uint32_t sh,
                             uint8_t *dst,
                             uint32_t dw,
                             uint32_t dh) {
    if (!src || !dst || sw == 0 || sh == 0 || dw == 0 || dh == 0) return 0;
    vImage_Buffer sb = { (void *)src, (vImagePixelCount)sh, (vImagePixelCount)sw, (size_t)sw * 4 };
    vImage_Buffer db = { (void *)dst, (vImagePixelCount)dh, (vImagePixelCount)dw, (size_t)dw * 4 };
    vImage_Error err = vImageScale_ARGB8888(&sb, &db, NULL, kvImageNoFlags);
    return err == kvImageNoError ? 1 : 0;
}
