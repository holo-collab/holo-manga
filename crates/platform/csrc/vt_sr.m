// VideoToolbox real-time AI video upscaling (VTLowLatencySuperResolutionScaler, macOS 26+ / iOS 26+).
// Uses runtime OS version + NSClassFromString lookup (no @available / no strong VT 26 class links)
// so binaries built for macOS 11 / iOS 16 link without clang_rt and run safely on older OS versions.

#import <Foundation/Foundation.h>
#import <CoreVideo/CoreVideo.h>
#import <CoreMedia/CoreMedia.h>
#import <Metal/Metal.h>
#import <VideoToolbox/VideoToolbox.h>
#include <stdint.h>

#if !TARGET_OS_SIMULATOR && (defined(__MAC_26_0) || defined(__IPHONE_26_0))

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"

static BOOL holo_os_26_or_later(void) {
    NSOperatingSystemVersion minVer = { 26, 0, 0 };
    return [[NSProcessInfo processInfo] isOperatingSystemAtLeastVersion:minVer];
}

static NSString *const kBt709ShaderSrc = @""
"#include <metal_stdlib>\n"
"using namespace metal;\n"
"\n"
"kernel void rgba_to_nv12(\n"
"    texture2d<float, access::read>  srcRgba [[texture(0)]],\n"
"    texture2d<float, access::write> dstY    [[texture(1)]],\n"
"    texture2d<float, access::write> dstUV   [[texture(2)]],\n"
"    uint2 gid [[thread_position_in_grid]])\n"
"{\n"
"    uint w = srcRgba.get_width();\n"
"    uint h = srcRgba.get_height();\n"
"    uint2 base = gid * 2u;\n"
"    if (base.x + 1u >= w || base.y + 1u >= h) return;\n"
"\n"
"    float3 sumRgb = float3(0.0);\n"
"    for (uint dy = 0u; dy < 2u; dy++) {\n"
"        for (uint dx = 0u; dx < 2u; dx++) {\n"
"            uint2 p = base + uint2(dx, dy);\n"
"            float3 rgb = clamp(srcRgba.read(p).rgb, 0.0, 1.0);\n"
"            sumRgb += rgb;\n"
"            float luma = dot(rgb, float3(0.2126, 0.7152, 0.0722));\n"
"            float yv = clamp(luma * (219.0 / 255.0) + (16.0 / 255.0), 0.0, 1.0);\n"
"            dstY.write(float4(yv, 0.0, 0.0, 1.0), p);\n"
"        }\n"
"    }\n"
"    float3 avg = sumRgb * 0.25;\n"
"    float cb = clamp(dot(avg, float3(-0.1146, -0.3854, 0.5000)) * (224.0 / 255.0) + (128.0 / 255.0), 0.0, 1.0);\n"
"    float cr = clamp(dot(avg, float3(0.5000, -0.4542, -0.0458)) * (224.0 / 255.0) + (128.0 / 255.0), 0.0, 1.0);\n"
"    dstUV.write(float4(cb, cr, 0.0, 1.0), gid);\n"
"}\n"
"\n"
"kernel void nv12_to_rgba(\n"
"    texture2d<float, access::read>  srcY    [[texture(0)]],\n"
"    texture2d<float, access::sample> srcUV  [[texture(1)]],\n"
"    texture2d<float, access::write> dstRgba [[texture(2)]],\n"
"    uint2 gid [[thread_position_in_grid]])\n"
"{\n"
"    uint w = dstRgba.get_width();\n"
"    uint h = dstRgba.get_height();\n"
"    if (gid.x >= w || gid.y >= h) return;\n"
"\n"
"    constexpr sampler s(coord::normalized, address::clamp_to_edge, filter::linear);\n"
"    float2 uvCoord = (float2(gid) + 0.5) / float2(float(w), float(h));\n"
"    float yv = srcY.read(gid).r;\n"
"    float2 uv = srcUV.sample(s, uvCoord).rg;\n"
"\n"
"    float y  = (yv   - (16.0 / 255.0)) * (255.0 / 219.0);\n"
"    float cb = (uv.x - (128.0 / 255.0)) * (255.0 / 224.0);\n"
"    float cr = (uv.y - (128.0 / 255.0)) * (255.0 / 224.0);\n"
"\n"
"    float3 rgb = float3(\n"
"        y + 1.5748 * cr,\n"
"        y - 0.187324 * cb - 0.468124 * cr,\n"
"        y + 1.8556 * cb\n"
"    );\n"
"    dstRgba.write(float4(clamp(rgb, 0.0, 1.0), 1.0), gid);\n"
"}\n";

@interface HoloVtLlsrSession : NSObject
@property (nonatomic, strong) id processor;
@property (nonatomic, strong) id<MTLComputePipelineState> psoToNv12;
@property (nonatomic, strong) id<MTLComputePipelineState> psoToRgba;
@property (nonatomic, assign) CVMetalTextureCacheRef texCache;
@property (nonatomic, assign) CVPixelBufferRef srcPB;
@property (nonatomic, assign) CVPixelBufferRef dstPB;
@property (nonatomic, assign) CVMetalTextureRef srcYRef;
@property (nonatomic, assign) CVMetalTextureRef srcUVRef;
@property (nonatomic, assign) CVMetalTextureRef dstYRef;
@property (nonatomic, assign) CVMetalTextureRef dstUVRef;
@property (nonatomic, strong) id<MTLTexture> srcYTex;
@property (nonatomic, strong) id<MTLTexture> srcUVTex;
@property (nonatomic, strong) id<MTLTexture> dstYTex;
@property (nonatomic, strong) id<MTLTexture> dstUVTex;
@property (nonatomic, assign) uint32_t inW;
@property (nonatomic, assign) uint32_t inH;
@property (nonatomic, assign) uint32_t outW;
@property (nonatomic, assign) uint32_t outH;
@end

@implementation HoloVtLlsrSession
- (void)cleanup {
    if (self.processor && holo_os_26_or_later()) {
        [(VTFrameProcessor *)self.processor endSession];
        self.processor = nil;
    }
    self.srcYTex = nil;
    self.srcUVTex = nil;
    self.dstYTex = nil;
    self.dstUVTex = nil;
    if (self.srcYRef) { CFRelease(self.srcYRef); self.srcYRef = NULL; }
    if (self.srcUVRef) { CFRelease(self.srcUVRef); self.srcUVRef = NULL; }
    if (self.dstYRef) { CFRelease(self.dstYRef); self.dstYRef = NULL; }
    if (self.dstUVRef) { CFRelease(self.dstUVRef); self.dstUVRef = NULL; }
    if (self.texCache) { CFRelease(self.texCache); self.texCache = NULL; }
    if (self.srcPB) { CFRelease(self.srcPB); self.srcPB = NULL; }
    if (self.dstPB) { CFRelease(self.dstPB); self.dstPB = NULL; }
}
- (void)dealloc {
    [self cleanup];
}
@end

static Class llsr_config_class(void) {
    return NSClassFromString(@"VTLowLatencySuperResolutionScalerConfiguration");
}

int apple_vt_llsr_supported(void) {
    @autoreleasepool {
        if (!holo_os_26_or_later()) return 0;
        Class cls = llsr_config_class();
        if (!cls || !NSClassFromString(@"VTFrameProcessor")) return 0;
        return [cls isSupported] ? 1 : 0;
    }
}

float apple_vt_llsr_pick_scale(uint32_t in_w, uint32_t in_h, uint32_t want_w, uint32_t want_h, uint32_t *out_w, uint32_t *out_h) {
    @autoreleasepool {
        if (!holo_os_26_or_later() || in_w < 96 || in_h < 96 || (in_w & 1) || (in_h & 1)) return 0.0f;
        Class cls = llsr_config_class();
        if (!cls || ![cls isSupported]) return 0.0f;
        NSArray<NSNumber *> *scales = [cls supportedScaleFactorsForFrameWidth:(NSInteger)in_w frameHeight:(NSInteger)in_h];
        if (!scales || scales.count == 0) return 0.0f;
        NSArray<NSNumber *> *sorted = [scales sortedArrayUsingSelector:@selector(compare:)];
        float chosen = sorted.lastObject.floatValue;
        for (NSNumber *s in sorted) {
            float sf = s.floatValue;
            if ((double)in_w * sf + 0.5 >= (double)want_w && (double)in_h * sf + 0.5 >= (double)want_h) {
                chosen = sf;
                break;
            }
        }
        id cfg = [[cls alloc] initWithFrameWidth:(NSInteger)in_w frameHeight:(NSInteger)in_h scaleFactor:chosen];
        if (!cfg) return 0.0f;
        NSDictionary *dstAttrs = [(id<VTFrameProcessorConfiguration>)cfg destinationPixelBufferAttributes];
        NSNumber *dw = dstAttrs[(id)kCVPixelBufferWidthKey];
        NSNumber *dh = dstAttrs[(id)kCVPixelBufferHeightKey];
        uint32_t ow = dw ? dw.unsignedIntValue : (uint32_t)llround((double)in_w * chosen);
        uint32_t oh = dh ? dh.unsignedIntValue : (uint32_t)llround((double)in_h * chosen);
        if (ow == 0 || oh == 0) return 0.0f;
        if (out_w) *out_w = ow;
        if (out_h) *out_h = oh;
        return chosen;
    }
}

void *apple_vt_llsr_create(void *mtl_device_ptr, uint32_t in_w, uint32_t in_h, float scale, uint32_t *out_w, uint32_t *out_h) {
    if (!mtl_device_ptr || !holo_os_26_or_later() || in_w < 96 || in_h < 96 || (in_w & 1) || (in_h & 1) || scale <= 1.0f) return NULL;
    @autoreleasepool {
        Class cfgCls = llsr_config_class();
        Class procCls = NSClassFromString(@"VTFrameProcessor");
        if (!cfgCls || !procCls || ![cfgCls isSupported]) return NULL;

        id<MTLDevice> dev = (__bridge id<MTLDevice>)mtl_device_ptr;
        id cfg = [[cfgCls alloc] initWithFrameWidth:(NSInteger)in_w frameHeight:(NSInteger)in_h scaleFactor:scale];
        if (!cfg) return NULL;

        NSDictionary *srcAttrs = [(id<VTFrameProcessorConfiguration>)cfg sourcePixelBufferAttributes];
        NSDictionary *dstAttrs = [(id<VTFrameProcessorConfiguration>)cfg destinationPixelBufferAttributes];
        NSNumber *dw = dstAttrs[(id)kCVPixelBufferWidthKey];
        NSNumber *dh = dstAttrs[(id)kCVPixelBufferHeightKey];
        uint32_t ow = dw ? dw.unsignedIntValue : (uint32_t)llround((double)in_w * scale);
        uint32_t oh = dh ? dh.unsignedIntValue : (uint32_t)llround((double)in_h * scale);
        if (ow == 0 || oh == 0 || (ow & 1) || (oh & 1)) return NULL;

        id proc = [[procCls alloc] init];
        NSError *err = nil;
        if (![(VTFrameProcessor *)proc startSessionWithConfiguration:cfg error:&err]) {
            return NULL;
        }

        NSDictionary *metalExtra = @{
            (id)kCVPixelBufferMetalCompatibilityKey: @YES,
            (id)kCVPixelBufferIOSurfacePropertiesKey: @{},
        };
        CFDictionaryRef srcResolved = NULL, dstResolved = NULL;
        CVPixelBufferCreateResolvedAttributesDictionary(NULL, (__bridge CFArrayRef)@[metalExtra, srcAttrs], &srcResolved);
        CVPixelBufferCreateResolvedAttributesDictionary(NULL, (__bridge CFArrayRef)@[metalExtra, dstAttrs], &dstResolved);

        CVPixelBufferRef srcPB = NULL, dstPB = NULL;
        CVReturn r1 = CVPixelBufferCreate(NULL, in_w, in_h, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, srcResolved, &srcPB);
        CVReturn r2 = CVPixelBufferCreate(NULL, ow, oh, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, dstResolved, &dstPB);
        if (srcResolved) CFRelease(srcResolved);
        if (dstResolved) CFRelease(dstResolved);
        if (r1 != kCVReturnSuccess || r2 != kCVReturnSuccess || !srcPB || !dstPB) {
            if (srcPB) CFRelease(srcPB);
            if (dstPB) CFRelease(dstPB);
            [(VTFrameProcessor *)proc endSession];
            return NULL;
        }

        CVMetalTextureCacheRef cache = NULL;
        if (CVMetalTextureCacheCreate(NULL, NULL, dev, NULL, &cache) != kCVReturnSuccess || !cache) {
            CFRelease(srcPB);
            CFRelease(dstPB);
            [(VTFrameProcessor *)proc endSession];
            return NULL;
        }

        NSDictionary *rwUsage = @{ (id)kCVMetalTextureUsage: @(MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite) };
        CVMetalTextureRef sY = NULL, sUV = NULL, dY = NULL, dUV = NULL;
        CVReturn tr1 = CVMetalTextureCacheCreateTextureFromImage(NULL, cache, srcPB, (__bridge CFDictionaryRef)rwUsage, MTLPixelFormatR8Unorm, in_w, in_h, 0, &sY);
        CVReturn tr2 = CVMetalTextureCacheCreateTextureFromImage(NULL, cache, srcPB, (__bridge CFDictionaryRef)rwUsage, MTLPixelFormatRG8Unorm, in_w / 2, in_h / 2, 1, &sUV);
        CVReturn tr3 = CVMetalTextureCacheCreateTextureFromImage(NULL, cache, dstPB, (__bridge CFDictionaryRef)rwUsage, MTLPixelFormatR8Unorm, ow, oh, 0, &dY);
        CVReturn tr4 = CVMetalTextureCacheCreateTextureFromImage(NULL, cache, dstPB, (__bridge CFDictionaryRef)rwUsage, MTLPixelFormatRG8Unorm, ow / 2, oh / 2, 1, &dUV);

        id<MTLTexture> sYTex = sY ? CVMetalTextureGetTexture(sY) : nil;
        id<MTLTexture> sUVTex = sUV ? CVMetalTextureGetTexture(sUV) : nil;
        id<MTLTexture> dYTex = dY ? CVMetalTextureGetTexture(dY) : nil;
        id<MTLTexture> dUVTex = dUV ? CVMetalTextureGetTexture(dUV) : nil;

        if (tr1 != kCVReturnSuccess || tr2 != kCVReturnSuccess || tr3 != kCVReturnSuccess || tr4 != kCVReturnSuccess ||
            !sYTex || !sUVTex || !dYTex || !dUVTex) {
            if (sY) CFRelease(sY);
            if (sUV) CFRelease(sUV);
            if (dY) CFRelease(dY);
            if (dUV) CFRelease(dUV);
            CFRelease(cache);
            CFRelease(srcPB);
            CFRelease(dstPB);
            [(VTFrameProcessor *)proc endSession];
            return NULL;
        }

        id<MTLLibrary> lib = [dev newLibraryWithSource:kBt709ShaderSrc options:nil error:&err];
        id<MTLFunction> f1 = lib ? [lib newFunctionWithName:@"rgba_to_nv12"] : nil;
        id<MTLFunction> f2 = lib ? [lib newFunctionWithName:@"nv12_to_rgba"] : nil;
        id<MTLComputePipelineState> p1 = f1 ? [dev newComputePipelineStateWithFunction:f1 error:&err] : nil;
        id<MTLComputePipelineState> p2 = f2 ? [dev newComputePipelineStateWithFunction:f2 error:&err] : nil;
        if (!p1 || !p2) {
            CFRelease(sY); CFRelease(sUV); CFRelease(dY); CFRelease(dUV);
            CFRelease(cache);
            CFRelease(srcPB); CFRelease(dstPB);
            [(VTFrameProcessor *)proc endSession];
            return NULL;
        }

        HoloVtLlsrSession *sess = [[HoloVtLlsrSession alloc] init];
        sess.processor = proc;
        sess.psoToNv12 = p1;
        sess.psoToRgba = p2;
        sess.texCache = cache;
        sess.srcPB = srcPB;
        sess.dstPB = dstPB;
        sess.srcYRef = sY;
        sess.srcUVRef = sUV;
        sess.dstYRef = dY;
        sess.dstUVRef = dUV;
        sess.srcYTex = sYTex;
        sess.srcUVTex = sUVTex;
        sess.dstYTex = dYTex;
        sess.dstUVTex = dUVTex;
        sess.inW = in_w;
        sess.inH = in_h;
        sess.outW = ow;
        sess.outH = oh;

        if (out_w) *out_w = ow;
        if (out_h) *out_h = oh;
        return (void *)CFBridgingRetain(sess);
    }
}

int apple_vt_llsr_run(void *handle, void *mtl_queue_ptr, void *src_tex_ptr, void *dst_tex_ptr, int64_t pts_idx) {
    if (!handle || !mtl_queue_ptr || !src_tex_ptr || !dst_tex_ptr || !holo_os_26_or_later()) return 0;
    @autoreleasepool {
        Class frameCls = NSClassFromString(@"VTFrameProcessorFrame");
        Class paramCls = NSClassFromString(@"VTLowLatencySuperResolutionScalerParameters");
        if (!frameCls || !paramCls) return 0;

        HoloVtLlsrSession *sess = (__bridge HoloVtLlsrSession *)handle;
        id<MTLCommandQueue> queue = (__bridge id<MTLCommandQueue>)mtl_queue_ptr;
        id<MTLTexture> srcTex = (__bridge id<MTLTexture>)src_tex_ptr;
        id<MTLTexture> dstTex = (__bridge id<MTLTexture>)dst_tex_ptr;

        id<MTLCommandBuffer> cb = [queue commandBuffer];
        if (!cb) return 0;

        id<MTLComputeCommandEncoder> enc1 = [cb computeCommandEncoder];
        [enc1 setComputePipelineState:sess.psoToNv12];
        [enc1 setTexture:srcTex atIndex:0];
        [enc1 setTexture:sess.srcYTex atIndex:1];
        [enc1 setTexture:sess.srcUVTex atIndex:2];
        MTLSize tg = MTLSizeMake(16, 16, 1);
        MTLSize g1 = MTLSizeMake(((sess.inW / 2) + 15) / 16, ((sess.inH / 2) + 15) / 16, 1);
        [enc1 dispatchThreadgroups:g1 threadsPerThreadgroup:tg];
        [enc1 endEncoding];

        CMTime pts = CMTimeMake(pts_idx, 60);
        id sf = [[frameCls alloc] initWithBuffer:sess.srcPB presentationTimeStamp:pts];
        id df = [[frameCls alloc] initWithBuffer:sess.dstPB presentationTimeStamp:pts];
        id params = [[paramCls alloc] initWithSourceFrame:sf destinationFrame:df];
        [(VTFrameProcessor *)sess.processor processWithCommandBuffer:cb parameters:params];

        id<MTLComputeCommandEncoder> enc2 = [cb computeCommandEncoder];
        [enc2 setComputePipelineState:sess.psoToRgba];
        [enc2 setTexture:sess.dstYTex atIndex:0];
        [enc2 setTexture:sess.dstUVTex atIndex:1];
        [enc2 setTexture:dstTex atIndex:2];
        MTLSize g2 = MTLSizeMake((sess.outW + 15) / 16, (sess.outH + 15) / 16, 1);
        [enc2 dispatchThreadgroups:g2 threadsPerThreadgroup:tg];
        [enc2 endEncoding];

        [cb commit];
        return 1;
    }
}

void apple_vt_llsr_destroy(void *handle) {
    if (!handle) return;
    @autoreleasepool {
        HoloVtLlsrSession *sess = (HoloVtLlsrSession *)CFBridgingRelease(handle);
        [sess cleanup];
    }
}

#pragma clang diagnostic pop

#else

int apple_vt_llsr_supported(void) { return 0; }
float apple_vt_llsr_pick_scale(uint32_t in_w, uint32_t in_h, uint32_t want_w, uint32_t want_h, uint32_t *out_w, uint32_t *out_h) {
    (void)in_w; (void)in_h; (void)want_w; (void)want_h; (void)out_w; (void)out_h;
    return 0.0f;
}
void *apple_vt_llsr_create(void *mtl_device_ptr, uint32_t in_w, uint32_t in_h, float scale, uint32_t *out_w, uint32_t *out_h) {
    (void)mtl_device_ptr; (void)in_w; (void)in_h; (void)scale; (void)out_w; (void)out_h;
    return NULL;
}
int apple_vt_llsr_run(void *handle, void *mtl_queue_ptr, void *src_tex_ptr, void *dst_tex_ptr, int64_t pts_idx) {
    (void)handle; (void)mtl_queue_ptr; (void)src_tex_ptr; (void)dst_tex_ptr; (void)pts_idx;
    return 0;
}
void apple_vt_llsr_destroy(void *handle) { (void)handle; }

#endif
