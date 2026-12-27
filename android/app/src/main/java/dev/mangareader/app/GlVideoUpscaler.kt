package dev.mangareader.app

import android.graphics.SurfaceTexture
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLSurface
import android.opengl.GLES11Ext
import android.opengl.GLES30
import android.os.Handler
import android.os.HandlerThread
import android.os.Process
import android.util.Log
import android.view.Surface
import java.util.Locale
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** Pure-JVM rules and GLSL ES 3.00 shaders for [GlVideoUpscaler] (unit-tested on JVM). */
object GlVideoUpscalerRules {
    fun normalizeMode(raw: String?): String = when (raw?.trim()?.lowercase(Locale.ROOT)) {
        "gsr" -> "gsr"
        "fsr" -> "fsr"
        else -> ""
    }

    fun isActiveMode(raw: String?): Boolean = normalizeMode(raw).isNotEmpty()

    /** Fullscreen quad vertex shader in OpenGL `(0,0)` bottom-left convention matching `SurfaceTexture`. */
    const val VERT_300_ES = """#version 300 es
out vec2 vUv;
void main() {
    vec2 uv = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1));
    vUv = uv;
    gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0);
}
"""

    /**
     * Single-pass Qualcomm Snapdragon GSR 1.0 shader reading zero-copy `GL_TEXTURE_EXTERNAL_OES`.
     * 5 hardware bilinear taps + directional gradient balance + anti-ringing clamp -> screen.
     */
    const val FRAG_GSR_300_ES = """#version 300 es
#extension GL_OES_EGL_image_external_essl3 : require
precision highp float;
in vec2 vUv;
uniform samplerExternalOES uTex;
uniform mat4 uStMatrix;
uniform vec2 uSrcSize;
out vec4 fragColor;

float fsr_luma(vec3 c) {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

void main() {
    vec2 inv = 1.0 / max(uSrcSize, vec2(16.0));
    vec2 uv = (uStMatrix * vec4(vUv, 0.0, 1.0)).xy;
    vec2 stepX = (uStMatrix * vec4(inv.x, 0.0, 0.0, 0.0)).xy;
    vec2 stepY = (uStMatrix * vec4(0.0, inv.y, 0.0, 0.0)).xy;
    vec3 c = texture(uTex, uv).rgb;
    vec3 n = texture(uTex, uv - stepY).rgb;
    vec3 s = texture(uTex, uv + stepY).rgb;
    vec3 w = texture(uTex, uv - stepX).rgb;
    vec3 e = texture(uTex, uv + stepX).rgb;
    float cl = fsr_luma(c);
    float nl = fsr_luma(n);
    float sl = fsr_luma(s);
    float wl = fsr_luma(w);
    float el = fsr_luma(e);
    float mn_l = min(min(min(nl, sl), min(wl, el)), cl);
    float mx_l = max(max(max(nl, sl), max(wl, el)), cl);
    float edge = mx_l - mn_l;
    float gx = abs(el - wl);
    float gy = abs(sl - nl);
    vec3 base = 0.25 * (n + s + w + e);
    vec3 detail = c - base;
    float strength = clamp(edge * 2.5, 0.0, 1.0) * 0.65 * (1.0 - 0.35 * clamp(abs(gx - gy) / max(edge, 1e-4), 0.0, 1.0));
    vec3 mn = min(min(min(n, s), min(w, e)), c);
    vec3 mx = max(max(max(n, s), max(w, e)), c);
    fragColor = vec4(clamp(c + detail * strength, mn, mx), 1.0);
}
"""

    /** Pass 1 of AMD FidelityFX Super Resolution 1 (EASU 12-tap directional filter from OES). */
    const val FRAG_FSR_EASU_OES_300_ES = """#version 300 es
#extension GL_OES_EGL_image_external_essl3 : require
precision highp float;
in vec2 vUv;
uniform samplerExternalOES uTex;
uniform mat4 uStMatrix;
uniform vec2 uSrcSize;
uniform vec2 uOutSize;
out vec4 fragColor;

float fsr_luma(vec3 c) {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

vec3 ld(vec2 p, vec2 srcSize) {
    vec2 uv = (clamp(p, vec2(0.0), srcSize - vec2(1.0)) + 0.5) / srcSize;
    return texture(uTex, (uStMatrix * vec4(uv, 0.0, 1.0)).xy).rgb;
}

vec3 easu_set(float w, float la, float lb, float lc, float ld_, float le) {
    float dir_x = ld_ - lb;
    float len_x = clamp(abs(dir_x) / max(max(abs(ld_ - lc), abs(lc - lb)), 1e-8), 0.0, 1.0);
    len_x = len_x * len_x;
    float dir_y = le - la;
    float len_y = clamp(abs(dir_y) / max(max(abs(le - lc), abs(lc - la)), 1e-8), 0.0, 1.0);
    len_y = len_y * len_y;
    return vec3(dir_x, dir_y, len_x + len_y) * w;
}

vec4 easu_tap(vec2 off, vec2 dir, vec2 len, float lob, float clp, vec3 c) {
    vec2 v = vec2(off.x * dir.x + off.y * dir.y, off.x * -dir.y + off.y * dir.x) * len;
    float d2 = min(v.x * v.x + v.y * v.y, clp);
    float wb = 2.0 / 5.0 * d2 - 1.0;
    float wa = lob * d2 - 1.0;
    wb = wb * wb;
    wa = wa * wa;
    wb = 25.0 / 16.0 * wb - (25.0 / 16.0 - 1.0);
    float w = wb * wa;
    return vec4(c * w, w);
}

void main() {
    vec2 srcSize = max(uSrcSize, vec2(16.0));
    vec2 pp = gl_FragCoord.xy * (srcSize / max(uOutSize, vec2(16.0))) - 0.5;
    vec2 fp = floor(pp);
    pp = pp - fp;
    vec3 b = ld(fp + vec2(0.0, -1.0), srcSize);
    vec3 c = ld(fp + vec2(1.0, -1.0), srcSize);
    vec3 e = ld(fp + vec2(-1.0, 0.0), srcSize);
    vec3 f = ld(fp, srcSize);
    vec3 g = ld(fp + vec2(1.0, 0.0), srcSize);
    vec3 h = ld(fp + vec2(2.0, 0.0), srcSize);
    vec3 i = ld(fp + vec2(-1.0, 1.0), srcSize);
    vec3 j = ld(fp + vec2(0.0, 1.0), srcSize);
    vec3 k = ld(fp + vec2(1.0, 1.0), srcSize);
    vec3 l = ld(fp + vec2(2.0, 1.0), srcSize);
    vec3 n = ld(fp + vec2(0.0, 2.0), srcSize);
    vec3 oo = ld(fp + vec2(1.0, 2.0), srcSize);
    float bl = fsr_luma(b);
    float cl = fsr_luma(c);
    float el = fsr_luma(e);
    float fl = fsr_luma(f);
    float gl = fsr_luma(g);
    float hl = fsr_luma(h);
    float il = fsr_luma(i);
    float jl = fsr_luma(j);
    float kl = fsr_luma(k);
    float ll = fsr_luma(l);
    float nl = fsr_luma(n);
    float ol = fsr_luma(oo);
    vec3 acc = easu_set((1.0 - pp.x) * (1.0 - pp.y), bl, el, fl, gl, jl);
    acc += easu_set(pp.x * (1.0 - pp.y), cl, fl, gl, hl, kl);
    acc += easu_set((1.0 - pp.x) * pp.y, fl, il, jl, kl, nl);
    acc += easu_set(pp.x * pp.y, gl, jl, kl, ll, ol);
    vec2 dir = acc.xy;
    float len = acc.z;
    float dir2 = dot(dir, dir);
    bool zero = dir2 < (1.0 / 32768.0);
    float dir_r = inversesqrt(max(dir2, 1e-30));
    if (zero) {
        dir_r = 1.0;
        dir.x = 1.0;
    }
    dir *= dir_r;
    len = len * 0.5;
    len = len * len;
    float stretch = dot(dir, dir) / max(abs(dir.x), abs(dir.y));
    vec2 len2 = vec2(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    float lob = 0.5 + (0.25 - 0.04 - 0.5) * len;
    float clp = 1.0 / lob;
    vec4 a = easu_tap(vec2(0.0, -1.0) - pp, dir, len2, lob, clp, b);
    a += easu_tap(vec2(1.0, -1.0) - pp, dir, len2, lob, clp, c);
    a += easu_tap(vec2(-1.0, 1.0) - pp, dir, len2, lob, clp, i);
    a += easu_tap(vec2(0.0, 1.0) - pp, dir, len2, lob, clp, j);
    a += easu_tap(vec2(0.0, 0.0) - pp, dir, len2, lob, clp, f);
    a += easu_tap(vec2(-1.0, 0.0) - pp, dir, len2, lob, clp, e);
    a += easu_tap(vec2(1.0, 1.0) - pp, dir, len2, lob, clp, k);
    a += easu_tap(vec2(2.0, 1.0) - pp, dir, len2, lob, clp, l);
    a += easu_tap(vec2(2.0, 0.0) - pp, dir, len2, lob, clp, h);
    a += easu_tap(vec2(1.0, 0.0) - pp, dir, len2, lob, clp, g);
    a += easu_tap(vec2(1.0, 2.0) - pp, dir, len2, lob, clp, oo);
    a += easu_tap(vec2(0.0, 2.0) - pp, dir, len2, lob, clp, n);
    vec3 lo = min(min(f, g), min(j, k));
    vec3 hi = max(max(f, g), max(j, k));
    fragColor = vec4(clamp(a.rgb / a.w, lo, hi), 1.0);
}
"""

    /** Pass 2 of AMD FidelityFX Super Resolution 1 (RCAS 5-tap sharpening with anti-ringing). */
    const val FRAG_FSR_RCAS_2D_300_ES = """#version 300 es
precision highp float;
uniform sampler2D uTex;
uniform float uSharpness;
out vec4 fragColor;

const float RCAS_LIMIT = 0.25 - 1.0 / 16.0;

float fsr_luma(vec3 c) {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

vec3 ld(ivec2 p, ivec2 last) {
    return texelFetch(uTex, clamp(p, ivec2(0), last), 0).rgb;
}

void main() {
    ivec2 last = textureSize(uTex, 0) - ivec2(1);
    ivec2 p = ivec2(gl_FragCoord.xy);
    vec3 b = ld(p + ivec2(0, -1), last);
    vec3 d = ld(p + ivec2(-1, 0), last);
    vec3 e = ld(p, last);
    vec3 f = ld(p + ivec2(1, 0), last);
    vec3 h = ld(p + ivec2(0, 1), last);
    float bl = fsr_luma(b);
    float dl = fsr_luma(d);
    float el = fsr_luma(e);
    float fl = fsr_luma(f);
    float hl = fsr_luma(h);
    float max_l = max(max(max(bl, dl), el), max(fl, hl));
    float min_l = min(min(min(bl, dl), el), min(fl, hl));
    float nz = 0.25 * (bl + dl + fl + hl) - el;
    nz = clamp(abs(nz) / max(max_l - min_l, 1e-7), 0.0, 1.0);
    nz = -0.5 * nz + 1.0;
    vec3 mn4 = min(min(b, d), min(f, h));
    vec3 mx4 = max(max(b, d), max(f, h));
    vec3 mn5 = min(mn4, e);
    vec3 mx5 = max(mx4, e);
    vec3 limit = min(mn5 / max(mx4, vec3(1e-7)), (1.0 - mx5) / max(1.0 - mn4, vec3(1e-7)));
    float lobe = -min(RCAS_LIMIT, 0.25 * min(limit.r, min(limit.g, limit.b))) * uSharpness;
    lobe *= nz;
    vec3 pix = (lobe * (b + d + h + f) + e) / (4.0 * lobe + 1.0);
    fragColor = vec4(clamp(pix, mn5, mx5), 1.0);
}
"""
}

/**
 * Zero-copy EGL 1.4 + OpenGL ES 3.0 `SurfaceTexture` (`GL_OES_EGL_image_external_essl3`)
 * hardware video upscaler.
 *
 * Wraps `videoSurfaceView`'s `Surface` so both `DirectMediaPlayer` (MP4/HLS) and `holo-player`
 * (MKV+ASS) decode 100% zero-copy into `decoderSurface`. Runs ONLY on `OnFrameAvailableListener`
 * (exact source FPS, zero wakes when paused or idle) and keeps single-plane HWC scanout while
 * `uiSurfaceView` is hidden. Never releases the caller-owned `outputSurface`.
 */
class GlVideoUpscaler(
    val outputSurface: Surface,
    initialOutW: Int,
    initialOutH: Int,
    initialSrcW: Int,
    initialSrcH: Int,
    initialMode: String,
) {
    companion object {
        private const val TAG = "GlVideoUpscaler"
        private const val INIT_TIMEOUT_MS = 1500L
        private const val RELEASE_TIMEOUT_MS = 1000L
    }

    private val thread = HandlerThread("holo-gl-upscaler", Process.THREAD_PRIORITY_DISPLAY)
    private val handler: Handler
    private val released = AtomicBoolean(false)
    private val stMatrix = FloatArray(16)

    @Volatile private var mode: String = GlVideoUpscalerRules.normalizeMode(initialMode).ifEmpty { "gsr" }
    @Volatile private var outW: Int = initialOutW.coerceAtLeast(0)
    @Volatile private var outH: Int = initialOutH.coerceAtLeast(0)
    @Volatile private var srcW: Int = initialSrcW.coerceAtLeast(0)
    @Volatile private var srcH: Int = initialSrcH.coerceAtLeast(0)

    private var eglDisplay: EGLDisplay = EGL14.EGL_NO_DISPLAY
    private var eglContext: EGLContext = EGL14.EGL_NO_CONTEXT
    private var eglSurface: EGLSurface = EGL14.EGL_NO_SURFACE
    private var oesTex = 0
    private var vao = 0
    private var gsrProg = 0
    private var gsrLocTex = -1
    private var gsrLocMat = -1
    private var gsrLocSrc = -1
    private var easuProg = 0
    private var easuLocTex = -1
    private var easuLocMat = -1
    private var easuLocSrc = -1
    private var easuLocOut = -1
    private var rcasProg = 0
    private var rcasLocTex = -1
    private var rcasLocSharp = -1
    private var midTex = 0
    private var midFbo = 0
    private var midW = 0
    private var midH = 0
    private var surfaceTexture: SurfaceTexture? = null
    @Volatile var decoderSurface: Surface? = null
        private set

    init {
        thread.start()
        handler = Handler(thread.looper)
        val latch = CountDownLatch(1)
        val initError = java.util.concurrent.atomic.AtomicReference<Throwable?>(null)
        handler.post {
            try {
                initGl()
            } catch (t: Throwable) {
                initError.set(t)
                teardownGl()
            } finally {
                latch.countDown()
            }
        }
        if (!latch.await(INIT_TIMEOUT_MS, TimeUnit.MILLISECONDS)) {
            release()
            throw IllegalStateException("GlVideoUpscaler EGL init timed out")
        }
        initError.get()?.let { err ->
            release()
            throw err
        }
        Log.i(TAG, "initialized zero-copy GLES3 upscaler mode=$mode out=${outW}x${outH} src=${srcW}x${srcH}")
    }

    fun setMode(newMode: String) {
        val norm = GlVideoUpscalerRules.normalizeMode(newMode)
        if (norm.isEmpty() || norm == mode || released.get()) return
        mode = norm
        Log.i(TAG, "mode switched to $mode")
        handler.post {
            if (!released.get() && norm == "fsr") {
                ensureFsrPrograms()
            }
        }
    }

    fun setOutputSize(w: Int, h: Int) {
        if (w <= 0 || h <= 0 || released.get()) return
        if (outW == w && outH == h) return
        outW = w
        outH = h
    }

    fun setSourceSize(w: Int, h: Int) {
        if (w <= 0 || h <= 0 || released.get()) return
        if (srcW == w && srcH == h) return
        srcW = w
        srcH = h
        handler.post {
            if (!released.get()) {
                try {
                    surfaceTexture?.setDefaultBufferSize(w, h)
                } catch (_: Throwable) {}
            }
        }
    }

    fun release() {
        if (!released.compareAndSet(false, true)) return
        val latch = CountDownLatch(1)
        val posted = handler.post {
            teardownGl()
            latch.countDown()
        }
        if (posted) {
            try {
                latch.await(RELEASE_TIMEOUT_MS, TimeUnit.MILLISECONDS)
            } catch (_: InterruptedException) {}
        }
        thread.quitSafely()
        Log.i(TAG, "released zero-copy GLES3 upscaler")
    }

    private fun initGl() {
        eglDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
        check(eglDisplay != EGL14.EGL_NO_DISPLAY) { "eglGetDisplay failed" }
        val vers = IntArray(2)
        check(EGL14.eglInitialize(eglDisplay, vers, 0, vers, 1)) { "eglInitialize failed" }

        val cfgAttribs = intArrayOf(
            EGL14.EGL_RENDERABLE_TYPE, 0x0040, // EGL_OPENGL_ES3_BIT_KHR
            EGL14.EGL_SURFACE_TYPE, EGL14.EGL_WINDOW_BIT,
            EGL14.EGL_RED_SIZE, 8,
            EGL14.EGL_GREEN_SIZE, 8,
            EGL14.EGL_BLUE_SIZE, 8,
            EGL14.EGL_ALPHA_SIZE, 0,
            EGL14.EGL_NONE,
        )
        val configs = arrayOfNulls<EGLConfig>(1)
        val numCfg = IntArray(1)
        check(EGL14.eglChooseConfig(eglDisplay, cfgAttribs, 0, configs, 0, 1, numCfg, 0) && numCfg[0] > 0) {
            "eglChooseConfig ES3 failed"
        }
        val config = configs[0]!!

        val ctxAttribs = intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 3, EGL14.EGL_NONE)
        eglContext = EGL14.eglCreateContext(eglDisplay, config, EGL14.EGL_NO_CONTEXT, ctxAttribs, 0)
        check(eglContext != EGL14.EGL_NO_CONTEXT) { "eglCreateContext ES3 failed" }

        val surfAttribs = intArrayOf(EGL14.EGL_NONE)
        eglSurface = EGL14.eglCreateWindowSurface(eglDisplay, config, outputSurface, surfAttribs, 0)
        check(eglSurface != EGL14.EGL_NO_SURFACE) { "eglCreateWindowSurface failed" }
        check(EGL14.eglMakeCurrent(eglDisplay, eglSurface, eglSurface, eglContext)) { "eglMakeCurrent failed" }
        EGL14.eglSwapInterval(eglDisplay, 0)

        val vaos = IntArray(1)
        GLES30.glGenVertexArrays(1, vaos, 0)
        vao = vaos[0]

        val texs = IntArray(1)
        GLES30.glGenTextures(1, texs, 0)
        oesTex = texs[0]
        GLES30.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTex)
        GLES30.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES30.GL_TEXTURE_MIN_FILTER, GLES30.GL_LINEAR)
        GLES30.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES30.GL_TEXTURE_MAG_FILTER, GLES30.GL_LINEAR)
        GLES30.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES30.GL_TEXTURE_WRAP_S, GLES30.GL_CLAMP_TO_EDGE)
        GLES30.glTexParameteri(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, GLES30.GL_TEXTURE_WRAP_T, GLES30.GL_CLAMP_TO_EDGE)

        gsrProg = linkProgram(GlVideoUpscalerRules.VERT_300_ES, GlVideoUpscalerRules.FRAG_GSR_300_ES)
        gsrLocTex = GLES30.glGetUniformLocation(gsrProg, "uTex")
        gsrLocMat = GLES30.glGetUniformLocation(gsrProg, "uStMatrix")
        gsrLocSrc = GLES30.glGetUniformLocation(gsrProg, "uSrcSize")
        if (mode == "fsr") {
            ensureFsrPrograms()
        }

        val st = SurfaceTexture(oesTex)
        if (srcW > 0 && srcH > 0) {
            st.setDefaultBufferSize(srcW, srcH)
        }
        st.setOnFrameAvailableListener({ renderFrame() }, handler)
        surfaceTexture = st
        decoderSurface = Surface(st)
    }

    private fun ensureFsrPrograms() {
        if (easuProg == 0) {
            easuProg = linkProgram(GlVideoUpscalerRules.VERT_300_ES, GlVideoUpscalerRules.FRAG_FSR_EASU_OES_300_ES)
            easuLocTex = GLES30.glGetUniformLocation(easuProg, "uTex")
            easuLocMat = GLES30.glGetUniformLocation(easuProg, "uStMatrix")
            easuLocSrc = GLES30.glGetUniformLocation(easuProg, "uSrcSize")
            easuLocOut = GLES30.glGetUniformLocation(easuProg, "uOutSize")
        }
        if (rcasProg == 0) {
            rcasProg = linkProgram(GlVideoUpscalerRules.VERT_300_ES, GlVideoUpscalerRules.FRAG_FSR_RCAS_2D_300_ES)
            rcasLocTex = GLES30.glGetUniformLocation(rcasProg, "uTex")
            rcasLocSharp = GLES30.glGetUniformLocation(rcasProg, "uSharpness")
        }
    }

    private fun ensureMidFbo(w: Int, h: Int) {
        if (midFbo != 0 && midW == w && midH == h) return
        if (midFbo != 0) {
            GLES30.glDeleteFramebuffers(1, intArrayOf(midFbo), 0)
            midFbo = 0
        }
        if (midTex != 0) {
            GLES30.glDeleteTextures(1, intArrayOf(midTex), 0)
            midTex = 0
        }
        val texs = IntArray(1)
        GLES30.glGenTextures(1, texs, 0)
        midTex = texs[0]
        GLES30.glBindTexture(GLES30.GL_TEXTURE_2D, midTex)
        GLES30.glTexImage2D(GLES30.GL_TEXTURE_2D, 0, GLES30.GL_RGBA8, w, h, 0, GLES30.GL_RGBA, GLES30.GL_UNSIGNED_BYTE, null)
        GLES30.glTexParameteri(GLES30.GL_TEXTURE_2D, GLES30.GL_TEXTURE_MIN_FILTER, GLES30.GL_NEAREST)
        GLES30.glTexParameteri(GLES30.GL_TEXTURE_2D, GLES30.GL_TEXTURE_MAG_FILTER, GLES30.GL_NEAREST)
        GLES30.glTexParameteri(GLES30.GL_TEXTURE_2D, GLES30.GL_TEXTURE_WRAP_S, GLES30.GL_CLAMP_TO_EDGE)
        GLES30.glTexParameteri(GLES30.GL_TEXTURE_2D, GLES30.GL_TEXTURE_WRAP_T, GLES30.GL_CLAMP_TO_EDGE)
        val fbos = IntArray(1)
        GLES30.glGenFramebuffers(1, fbos, 0)
        midFbo = fbos[0]
        GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, midFbo)
        GLES30.glFramebufferTexture2D(GLES30.GL_FRAMEBUFFER, GLES30.GL_COLOR_ATTACHMENT0, GLES30.GL_TEXTURE_2D, midTex, 0)
        GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, 0)
        midW = w
        midH = h
    }

    private fun renderFrame() {
        if (released.get() || eglSurface == EGL14.EGL_NO_SURFACE) return
        val st = surfaceTexture ?: return
        try {
            st.updateTexImage()
            st.getTransformMatrix(stMatrix)
        } catch (t: Throwable) {
            Log.w(TAG, "updateTexImage failed: ${t.message}")
            return
        }

        var w = outW
        var h = outH
        if (w <= 0 || h <= 0) {
            val q = IntArray(1)
            EGL14.eglQuerySurface(eglDisplay, eglSurface, EGL14.EGL_WIDTH, q, 0)
            w = q[0]
            EGL14.eglQuerySurface(eglDisplay, eglSurface, EGL14.EGL_HEIGHT, q, 0)
            h = q[0]
        }
        if (w <= 0 || h <= 0) return

        val sw = (if (srcW > 0) srcW else w).toFloat()
        val sh = (if (srcH > 0) srcH else h).toFloat()

        GLES30.glBindVertexArray(vao)
        GLES30.glDisable(GLES30.GL_BLEND)
        GLES30.glDisable(GLES30.GL_DEPTH_TEST)

        if (mode == "fsr") {
            ensureFsrPrograms()
            ensureMidFbo(w, h)
            GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, midFbo)
            GLES30.glViewport(0, 0, w, h)
            GLES30.glUseProgram(easuProg)
            GLES30.glActiveTexture(GLES30.GL_TEXTURE0)
            GLES30.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTex)
            GLES30.glUniform1i(easuLocTex, 0)
            GLES30.glUniformMatrix4fv(easuLocMat, 1, false, stMatrix, 0)
            GLES30.glUniform2f(easuLocSrc, sw, sh)
            GLES30.glUniform2f(easuLocOut, w.toFloat(), h.toFloat())
            GLES30.glDrawArrays(GLES30.GL_TRIANGLE_STRIP, 0, 4)

            GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, 0)
            GLES30.glViewport(0, 0, w, h)
            GLES30.glUseProgram(rcasProg)
            GLES30.glActiveTexture(GLES30.GL_TEXTURE0)
            GLES30.glBindTexture(GLES30.GL_TEXTURE_2D, midTex)
            GLES30.glUniform1i(rcasLocTex, 0)
            GLES30.glUniform1f(rcasLocSharp, 0.87f)
            GLES30.glDrawArrays(GLES30.GL_TRIANGLE_STRIP, 0, 4)
        } else {
            GLES30.glBindFramebuffer(GLES30.GL_FRAMEBUFFER, 0)
            GLES30.glViewport(0, 0, w, h)
            GLES30.glUseProgram(gsrProg)
            GLES30.glActiveTexture(GLES30.GL_TEXTURE0)
            GLES30.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, oesTex)
            GLES30.glUniform1i(gsrLocTex, 0)
            GLES30.glUniformMatrix4fv(gsrLocMat, 1, false, stMatrix, 0)
            GLES30.glUniform2f(gsrLocSrc, sw, sh)
            GLES30.glDrawArrays(GLES30.GL_TRIANGLE_STRIP, 0, 4)
        }

        EGL14.eglSwapBuffers(eglDisplay, eglSurface)
    }

    private fun compileShader(type: Int, src: String): Int {
        val shader = GLES30.glCreateShader(type)
        GLES30.glShaderSource(shader, src)
        GLES30.glCompileShader(shader)
        val ok = IntArray(1)
        GLES30.glGetShaderiv(shader, GLES30.GL_COMPILE_STATUS, ok, 0)
        if (ok[0] == 0) {
            val log = GLES30.glGetShaderInfoLog(shader)
            GLES30.glDeleteShader(shader)
            throw IllegalStateException("GLSL compile failed: $log")
        }
        return shader
    }

    private fun linkProgram(vertSrc: String, fragSrc: String): Int {
        val vs = compileShader(GLES30.GL_VERTEX_SHADER, vertSrc)
        val fs = try {
            compileShader(GLES30.GL_FRAGMENT_SHADER, fragSrc)
        } catch (t: Throwable) {
            GLES30.glDeleteShader(vs)
            throw t
        }
        val prog = GLES30.glCreateProgram()
        GLES30.glAttachShader(prog, vs)
        GLES30.glAttachShader(prog, fs)
        GLES30.glLinkProgram(prog)
        GLES30.glDeleteShader(vs)
        GLES30.glDeleteShader(fs)
        val ok = IntArray(1)
        GLES30.glGetProgramiv(prog, GLES30.GL_LINK_STATUS, ok, 0)
        if (ok[0] == 0) {
            val log = GLES30.glGetProgramInfoLog(prog)
            GLES30.glDeleteProgram(prog)
            throw IllegalStateException("GLSL link failed: $log")
        }
        return prog
    }

    private fun teardownGl() {
        try {
            surfaceTexture?.setOnFrameAvailableListener(null)
        } catch (_: Throwable) {}
        try {
            decoderSurface?.release()
        } catch (_: Throwable) {}
        decoderSurface = null
        try {
            surfaceTexture?.release()
        } catch (_: Throwable) {}
        surfaceTexture = null

        if (eglDisplay != EGL14.EGL_NO_DISPLAY) {
            if (midFbo != 0) GLES30.glDeleteFramebuffers(1, intArrayOf(midFbo), 0)
            if (midTex != 0) GLES30.glDeleteTextures(1, intArrayOf(midTex), 0)
            if (oesTex != 0) GLES30.glDeleteTextures(1, intArrayOf(oesTex), 0)
            if (vao != 0) GLES30.glDeleteVertexArrays(1, intArrayOf(vao), 0)
            if (gsrProg != 0) GLES30.glDeleteProgram(gsrProg)
            if (easuProg != 0) GLES30.glDeleteProgram(easuProg)
            if (rcasProg != 0) GLES30.glDeleteProgram(rcasProg)
            midFbo = 0; midTex = 0; oesTex = 0; vao = 0; gsrProg = 0; easuProg = 0; rcasProg = 0
            EGL14.eglMakeCurrent(eglDisplay, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
            if (eglSurface != EGL14.EGL_NO_SURFACE) EGL14.eglDestroySurface(eglDisplay, eglSurface)
            if (eglContext != EGL14.EGL_NO_CONTEXT) EGL14.eglDestroyContext(eglDisplay, eglContext)
            EGL14.eglTerminate(eglDisplay)
        }
        eglSurface = EGL14.EGL_NO_SURFACE
        eglContext = EGL14.EGL_NO_CONTEXT
        eglDisplay = EGL14.EGL_NO_DISPLAY
    }
}
