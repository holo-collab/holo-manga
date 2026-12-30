package dev.mangareader.app

import android.app.Activity
import android.app.Dialog
import android.app.NotificationManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.CancellationSignal
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.provider.MediaStore
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.hardware.display.DisplayManager
import android.util.Log
import android.view.Choreographer
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.webkit.CookieManager
import android.webkit.WebChromeClient
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.File
import java.security.KeyStore
import java.text.SimpleDateFormat
import java.util.Arrays
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Thin Android host for Holo Manga (`manga-reader-rs`):
 * - Full-screen Rust OpenGL ES 3.0 SurfaceView (Dark Holo Library + 120Hz GPU Manga Reader)
 * - Mihon / Tachiyomi ExtensionHost (runs real extension APKs on IO thread pool)
 * - Built-in Cloudflare WebView solver sharing CookieManager with OkHttp
 */
class MainActivity : Activity() {
    fun onUiMessages(json: String) {
        UiMessages.update(this, json)
        main.post {
            libraryNotifier.refreshChannels()
            translateNotifier.refreshChannels()
        }
    }

    companion object {
        const val PIP_ACTION = "dev.mangareader.app.PIP_ACTION"

        /** The window is up, so its engine and extensions can take an automatic update. */
        @Volatile var live = false
        @Volatile private var activeRef: java.lang.ref.WeakReference<MainActivity>? = null

        fun deliverAppUpdateInstallDone(note: String) {
            activeRef?.get()?.let { act ->
                act.main.post { act.nativeAppUpdateNews(3, false, 0L, 0L, uiText(note)) }
            }
        }

        fun deliverAppUpdateInstallCancelled() {
            activeRef?.get()?.let { act ->
                act.main.post { act.nativeAppUpdateNews(4, false, 0L, 0L, "") }
            }
        }

        fun deliverAppUpdateInstallError(message: String) {
            activeRef?.get()?.let { act ->
                act.main.post { act.nativeAppUpdateNews(5, false, 0L, 0L, message) }
            }
        }

        fun fetchLanCacheCover(url: String, key: String): ByteArray? =
            activeRef?.get()?.runCatching { nativeLanCacheFetchCover(url, key) }?.getOrNull()

        fun fetchLanCachePage(sourceId: Long, url: String): ByteArray? =
            activeRef?.get()?.runCatching { nativeLanCacheFetchPage(sourceId, url) }?.getOrNull()
        init {
            System.loadLibrary("mangareader")
        }
        private const val GLOBAL_SEARCH_LIMIT_S = 20L
        private const val EPISODE_STEP_S = 10L
        private const val REQ_PICK_FOLDER = 301
        private const val REQ_RESTORE_BACKUP = 302
        private const val REQ_CREATE_BACKUP = 303
        private const val REQ_AUTO_BACKUP_FOLDER = 304
        private const val REQ_SCAN_QR = 305
        private const val REQ_BLE_PERMS = 306
        private const val VAULT_BIO_ALIAS = "holo_manga_private_bio_key_v1"
        private const val VAULT_BIO_FILE = "private_bio.bin"
    }

    private fun bgThreadFactory(
        prefix: String,
        priority: Int = android.os.Process.THREAD_PRIORITY_BACKGROUND,
    ): java.util.concurrent.ThreadFactory {
        val seq = java.util.concurrent.atomic.AtomicInteger(1)
        return java.util.concurrent.ThreadFactory { task ->
            Thread({
                try {
                    android.os.Process.setThreadPriority(priority)
                } catch (_: Throwable) {
                }
                try {
                    nativePinCurrentThread(true)
                } catch (_: Throwable) {
                }
                task.run()
            }, "holo-$prefix-${seq.getAndIncrement()}").apply { isDaemon = true }
        }
    }

    private val main = Handler(Looper.getMainLooper())
    // Dedicated low-priority E-core pools so reading/UI never wait behind covers, searches,
    // migrations, or library sync, and background work never pegs high-wattage Prime/P-cores.
    private val ioPool = Executors.newFixedThreadPool(4, bgThreadFactory("io"))
    // Add-on downloads (Qualcomm's files, the translation pack) have their own threads, so a
    // long one never holds up chapters, pages or covers.
    private val addonPool = Executors.newFixedThreadPool(2, bgThreadFactory("addon", android.os.Process.THREAD_PRIORITY_LOWEST))
    private val npuCancel = java.util.concurrent.atomic.AtomicBoolean(false)
    private val packCancel = java.util.concurrent.atomic.AtomicBoolean(false)
    private val tioCancel = java.util.concurrent.atomic.AtomicBoolean(false)
    private val appUpdateCancel = java.util.concurrent.atomic.AtomicBoolean(false)
    @Volatile
    private var pendingInstallApk: java.io.File? = null
    @Volatile
    private var debugUpdateUrl: String? = null
    private val pagePool = ExtensionCalls.pageExecutor()
    private val updatePool = Executors.newFixedThreadPool(6, bgThreadFactory("update"))
    /**
     * Covers newest-first: a fast scroll queues a cover for every row it passes,
     * and the ones on screen now are the last asked for. Oldest-first made them
     * wait behind everything already scrolled past.
     */
    private val coverPool = java.util.concurrent.ThreadPoolExecutor(
        4, 4, 30L, java.util.concurrent.TimeUnit.SECONDS,
        object : java.util.concurrent.LinkedBlockingDeque<Runnable>() {
            override fun offer(e: Runnable): Boolean {
                while (size >= 64) pollLast()
                return offerFirst(e)
            }
        },
        bgThreadFactory("cover"),
    )
    private lateinit var libraryNotifier: LibraryUpdateNotifier
    private lateinit var translateNotifier: TranslateNotifier
    private var bleManager: BleNearbyManager? = null
    private var pendingBleAction: (() -> Unit)? = null
    private val searchPool = Executors.newFixedThreadPool(6, bgThreadFactory("search"))
    // Search all sources: six at a time, each given 20 s, and searches the
    // person has since replaced are dropped before they start.
    private val globalSearchPool = Executors.newFixedThreadPool(6, bgThreadFactory("gsearch"))
    private val globalSearchWorkers = Executors.newCachedThreadPool(bgThreadFactory("gworker"))
    @Volatile private var latestGlobalSearch = ""
    @Volatile private var globalSearchEpoch = 0L
    @Volatile private var migrateSearchEpoch = 0L
    @Volatile private var readerPageEpoch = 0L
    private val pageTaskSeq = java.util.concurrent.atomic.AtomicLong(0L)
    @Volatile private var latestMigrateMatch = ""
    private val downloadPool = Executors.newFixedThreadPool(3, bgThreadFactory("dl", android.os.Process.THREAD_PRIORITY_LOWEST))
    private lateinit var extHost: ExtensionHost
    private lateinit var rootLayout: FrameLayout
    private lateinit var uiSurfaceView: SurfaceView
    private lateinit var videoSurfaceView: SurfaceView
    private lateinit var directPlayer: DirectMediaPlayer
    private var videoOverlayVisible = false
    private var videoOverlayW = 0
    private var videoOverlayH = 0
    private var videoOverlayFps = 0f
    private var lastAppliedVideoHz = -1f
    @Volatile private var videoUpscalerMode: String = "off"
    private var glVideoUpscaler: GlVideoUpscaler? = null
    private var activeDecoderSurface: Surface? = null
    private var rawVideoSurfW = 0
    private var rawVideoSurfH = 0
    @Volatile private var uiLayerVisible = true
    private val uiLayerLock = Any()
    private lateinit var scaleDetector: ScaleGestureDetector
    private lateinit var inlineSearch: EditText
    /** The typing line laid over the field of the app's own question box (password, name, address). */
    private lateinit var promptInput: EditText
    private var suppressPromptCallback = false
    private var promptVisible = false
    private var suppressSearchCallback = false
    private var pendingBackupSaveUri: Uri? = null
    private var pendingBackupPrivate = false
    private var presetRestorePrivate = false
    private var biometricPromptActive = false
    private var pickingDocument = false
    private var secureScreenActive = false
    private var pinching = false
    private var wasMultiTouch = false
    private var velocityTracker: VelocityTracker? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        runCatching { nativePinCurrentThread(false) }
        eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor.onCloudflareHost = { host ->
            runCatching { nativeCloudflareDetected(host) }
        }
        live = true
        activeRef = java.lang.ref.WeakReference(this)
        captureDebugUpdateUrl(intent)
        libraryNotifier = LibraryUpdateNotifier(this)
        translateNotifier = TranslateNotifier(this)
        extHost = ExtensionHost(applicationContext)
        ExtensionHost.current = extHost
        TrackerGate.ext = extHost
        val pipFilter = android.content.IntentFilter(PIP_ACTION)
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(pipReceiver, pipFilter, RECEIVER_NOT_EXPORTED)
        else @Suppress("UnspecifiedRegisterReceiverFlag") registerReceiver(pipReceiver, pipFilter)
        val density = resources.displayMetrics.density

        scaleDetector = ScaleGestureDetector(this, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
                pinching = true
                wasMultiTouch = true
                nativePinch(0, 1.0f, detector.focusX, detector.focusY)
                return true
            }
            override fun onScale(detector: ScaleGestureDetector): Boolean {
                nativePinch(1, detector.scaleFactor, detector.focusX, detector.focusY)
                return true
            }
            override fun onScaleEnd(detector: ScaleGestureDetector) {
                pinching = false
                nativePinch(2, 1.0f, detector.focusX, detector.focusY)
            }
        })

        val maxFlingVel = ViewConfiguration.get(this).scaledMaximumFlingVelocity.toFloat()
        val root = object : FrameLayout(this) {
            override fun onTouchEvent(ev: MotionEvent): Boolean {
                scaleDetector.onTouchEvent(ev)
                // The system took the touch away (its Back swipe from a side edge, Home or
                // app-switch from the bottom): whatever the finger or fingers started ends with
                // nothing done. Before the multi-finger check, so two fingers cancel too.
                if (ev.actionMasked == MotionEvent.ACTION_CANCEL) {
                    velocityTracker?.recycle()
                    velocityTracker = null
                    wasMultiTouch = false
                    nativeTouch(3, ev.x, ev.y)
                    return true
                }
                if (ev.pointerCount > 1) {
                    wasMultiTouch = true
                }
                if (pinching || ev.pointerCount > 1) {
                    velocityTracker?.recycle()
                    velocityTracker = null
                    return true
                }
                when (ev.actionMasked) {
                    MotionEvent.ACTION_DOWN -> {
                        wasMultiTouch = false
                        velocityTracker?.recycle()
                        velocityTracker = VelocityTracker.obtain().also { it.addMovement(ev) }
                        nativeTouch(0, ev.x, ev.y)
                        return true
                    }
                    MotionEvent.ACTION_MOVE -> {
                        if (wasMultiTouch) {
                            wasMultiTouch = false
                            velocityTracker?.recycle()
                            velocityTracker = VelocityTracker.obtain().also { it.addMovement(ev) }
                            nativeTouch(4, ev.x, ev.y)
                            return true
                        }
                        velocityTracker?.addMovement(ev)
                        nativeTouch(1, ev.x, ev.y)
                        return true
                    }
                    MotionEvent.ACTION_UP -> {
                        if (wasMultiTouch) {
                            wasMultiTouch = false
                            velocityTracker?.recycle()
                            velocityTracker = null
                            nativeTouch(3, ev.x, ev.y)
                            return true
                        }
                        val vt = velocityTracker
                        var vx = 0f
                        var vy = 0f
                        if (vt != null) {
                            vt.addMovement(ev)
                            vt.computeCurrentVelocity(1000, maxFlingVel)
                            vx = vt.xVelocity
                            vy = vt.yVelocity
                            vt.recycle()
                            velocityTracker = null
                        }
                        nativeTouchUp(ev.x, ev.y, vx, vy)
                        return true
                    }
                }
                return super.onTouchEvent(ev)
            }
        }.apply {
            setBackgroundColor(Color.parseColor("#0C0C0C"))
            addOnLayoutChangeListener { _, l, t, r, b, ol, ot, or, ob ->
                if ((r - l != or - ol || b - t != ob - ot) && videoOverlayVisible) {
                    applyVideoOverlayLayout()
                }
            }
            setOnApplyWindowInsetsListener { v, insets ->
                if (Build.VERSION.SDK_INT >= 30) {
                    val i = insets.getInsets(
                        android.view.WindowInsets.Type.systemBars()
                            or android.view.WindowInsets.Type.displayCutout()
                    )
                    nativeInsets(i.top, i.bottom)
                    // How wide the system's own gesture strip (Back) is at each side edge: the
                    // app leaves a drag that starts inside it to the system.
                    val g = insets.getInsets(android.view.WindowInsets.Type.systemGestures())
                    val e = PlayerGestures.edgeStrips(g.left, g.right, resources.displayMetrics.widthPixels)
                    nativeGestureInsets(e[0], e[1])
                    // The keyboard's height (0 when it is down): the question box stays above it.
                    nativeKeyboard(insets.getInsets(android.view.WindowInsets.Type.ime()).bottom)
                } else {
                    @Suppress("DEPRECATION")
                    nativeInsets(insets.stableInsetTop, insets.stableInsetBottom)
                    if (Build.VERSION.SDK_INT >= 29) {
                        @Suppress("DEPRECATION")
                        val g = insets.systemGestureInsets
                        val e = PlayerGestures.edgeStrips(g.left, g.right, resources.displayMetrics.widthPixels)
                        nativeGestureInsets(e[0], e[1])
                    }
                }
                v.onApplyWindowInsets(insets)
            }
        }

        rootLayout = root

        directPlayer = DirectMediaPlayer(
            context = applicationContext,
            main = main,
            surfaceProvider = { activeDecoderSurface },
            callbacks = object : DirectMediaPlayer.Callbacks {
                override fun onOverlay(active: Boolean, w: Int, h: Int, fps: Float) {
                    if (active && w > 0 && h > 0) {
                        glVideoUpscaler?.setSourceSize(w, h)
                    }
                    nativeDirectOverlay(active, w, h, fps)
                }
                override fun onSubOverlay(w: Int, h: Int, rgba: ByteArray?, nx: Float, ny: Float, nw: Float, nh: Float) {
                    nativeDirectSubOverlay(w, h, rgba, nx, ny, nw, nh)
                }
                override fun onState(playing: Boolean, buffering: Boolean, posMs: Long, durMs: Long, w: Int, h: Int) {
                    nativeDirectState(playing, buffering, posMs, durMs, w, h)
                }
                override fun onTracks(json: String) {
                    nativeDirectTracks(json)
                }
                override fun onEnded() {
                    nativeDirectEnded()
                }
                override fun onFailover(
                    origUrl: String,
                    origHeaders: Map<String, String>,
                    posMs: Long,
                    paused: Boolean,
                    speed: Float,
                    origAudioJson: String,
                ) {
                    failoverToHoloPlayer(origUrl, origHeaders, posMs, paused, speed, origAudioJson)
                }
            },
        )

        // Dedicated hardware DPU video SurfaceView behind the UI SurfaceView (`z = -2`).
        // Hidden (`GONE`) outside direct-overlay video playback so Library / Reader / Webtoon
        // run on a single opaque Vulkan/GLES3 surface with zero extra HWC layers.
        videoSurfaceView = SurfaceView(this).apply {
            visibility = View.GONE
            isClickable = false
            isFocusable = false
            holder.addCallback(object : SurfaceHolder.Callback {
                override fun surfaceCreated(holder: SurfaceHolder) {
                    refreshVideoDecoderSurface(forceNotify = true)
                    if (videoOverlayFps > 1f) {
                        applyVideoSurfaceFrameRate(videoOverlayFps)
                    }
                }
                override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
                    rawVideoSurfW = width
                    rawVideoSurfH = height
                    glVideoUpscaler?.setOutputSize(width, height)
                    if (videoOverlayFps > 1f) {
                        applyVideoSurfaceFrameRate(videoOverlayFps)
                    }
                }
                override fun surfaceDestroyed(holder: SurfaceHolder) {
                    rawVideoSurfW = 0
                    rawVideoSurfH = 0
                    glVideoUpscaler?.release()
                    glVideoUpscaler = null
                    activeDecoderSurface = null
                    if (directPlayer.isActive()) {
                        directPlayer.detachSurface()
                    }
                    nativeVideoSurfaceDestroyed()
                }
            })
        }
        root.addView(
            videoSurfaceView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT,
                Gravity.CENTER,
            ),
        )

        val surfaceView = SurfaceView(this).apply {
            isClickable = false
            isFocusable = false
        }
        uiSurfaceView = surfaceView
        surfaceView.setZOrderMediaOverlay(true)
        surfaceView.holder.setFormat(android.graphics.PixelFormat.RGBA_8888)
        surfaceView.holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
                onSetUiLayerVisible(true)
                nativeSurfaceReady(holder.surface)
            }
            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
                nativeSurfaceReady(holder.surface)
            }
            override fun surfaceDestroyed(holder: SurfaceHolder) {
                nativeSurfaceDestroyed()
            }
        })
        root.addView(
            surfaceView,
            FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        )

        // Seamless Dark Holo inline live-search EditText positioned directly over the action bar
        inlineSearch = EditText(this).apply {
            visibility = View.GONE
            setSingleLine(true)
            setTextColor(Color.parseColor("#F5F5F5"))
            setHintTextColor(Color.parseColor("#7A7A7A"))
            textSize = 16f
            background = null
            imeOptions = EditorInfo.IME_ACTION_SEARCH or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            setPadding((4 * density).toInt(), 0, (4 * density).toInt(), 0)
            gravity = Gravity.CENTER_VERTICAL
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    if (!suppressSearchCallback) {
                        nativeInlineSearchChanged(s?.toString() ?: "")
                    }
                }
            })
            setOnEditorActionListener { _, actionId, _ ->
                if (actionId == EditorInfo.IME_ACTION_SEARCH || actionId == EditorInfo.IME_ACTION_DONE) {
                    val q = text?.toString() ?: ""
                    val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager
                    imm?.hideSoftInputFromWindow(windowToken, 0)
                    nativeInlineSearchSubmit(q)
                    true
                } else {
                    false
                }
            }
        }
        root.addView(inlineSearch, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (46 * density).toInt()))

        // The app draws its question box itself; this line sits exactly on its field so the
        // phone's keyboard has something real to type into. It has no background of its own.
        promptInput = EditText(this).apply {
            visibility = View.GONE
            setSingleLine(true)
            textSize = 16f
            background = null
            gravity = Gravity.CENTER_VERTICAL
            setPadding((16 * density).toInt(), 0, (16 * density).toInt(), 0)
            imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    if (!suppressPromptCallback) nativePromptText(s?.toString() ?: "")
                }
            })
            setOnEditorActionListener { _, actionId, event ->
                val enter = event != null && event.keyCode == android.view.KeyEvent.KEYCODE_ENTER &&
                    event.action == android.view.KeyEvent.ACTION_DOWN
                if (actionId == EditorInfo.IME_ACTION_DONE || enter) {
                    nativePromptDone()
                    true
                } else {
                    false
                }
            }
        }
        root.addView(promptInput, FrameLayout.LayoutParams(0, 0))
        setContentView(root)

        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT
            ) { nativeBack() }
        }

        nativeInit(this, filesDir.absolutePath, density, resources.configuration.fontScale)
        sendSystemLook(resources.configuration)
        sendReduceMotion()
        nativePrivateCapabilities(canUseBiometrics(), hasPrivateBiometric())
        sendLiveUpdateStatus()
        nativeInitNpu(
            applicationInfo.nativeLibraryDir,
            NpuRuntime.npuDir(this).absolutePath,
            NpuRuntime.cacheDir(this).absolutePath,
            NpuRuntime.statusSummary(this),
            NpuRuntime.isInstalled(this),
            NpuRuntime.detectChip().isQualcomm,
        )
        nativeSetPackFiles(TranslatePack.spec())
        reportAddonDisk()
        onReloadExtensions()
        handleBackupIntent(intent)
        // A sign-in return or website deep link can start the app afresh: it waits for the engine, then goes in.
        intent?.dataString?.let { TrackerReturn.receive(it) }
        TrackerReturn.engineReady { nativeTrackerReturn(it) }
        intent?.dataString?.let { DeepLink.receive(it) }
        DeepLink.engineReady { nativeDeepLink(it) }
        intent?.getStringExtra("holo_debug")?.let { DebugHooks.run(it, this) }
    }

    override fun onNewIntent(intent: Intent?) {
        super.onNewIntent(intent)
        captureDebugUpdateUrl(intent)
        if (intent != null) handleBackupIntent(intent)
        intent?.dataString?.let { TrackerReturn.receive(it) }
        intent?.dataString?.let { DeepLink.receive(it) }
        intent?.getStringExtra("holo_debug")?.let { DebugHooks.run(it, this) }
    }

    private fun isDebuggableBuild(): Boolean =
        (applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) != 0

    private fun captureDebugUpdateUrl(intent: Intent?) {
        if (!isDebuggableBuild()) return
        val raw = intent?.getStringExtra("update_url")?.trim() ?: return
        if (raw.startsWith("http://") && AppUpdater.isAllowedUrl(raw, allowLoopback = true)) {
            debugUpdateUrl = raw
        }
    }

    /** Test aid (see [DebugHooks]): post a sample finished-update notification. */
    fun debugSampleNotification() {
        main.post {
            libraryNotifier.done(
                7, 5, 12,
                "2\tMy Girlfriend Was Already Fully Trained, She's Likely Aiming for My Older Brother\n1\tMy Neighbor Ms. Kurokawa\n1\tPonkotsu Fuukiiin to Skaato take ga Futekisetsu na JK no Hanashi\n1\tBerserk\n1\tAstra Lost in Space\n1\tAll You Need Is Kill\n1\tBetrothed to a Fox Demon",
                false,
            )
        }
    }

    /** Test aid (debuggable builds only, see [DebugHooks]): posts a 10-step live update progress notification. */
    fun debugSampleLiveUpdate() {
        if (!isDebuggableBuild()) return
        Thread {
            for (i in 0..10) {
                main.post {
                    libraryNotifier.progress(i, 10, "Sample Manga #$i", false)
                }
                Thread.sleep(1200)
            }
            main.post {
                libraryNotifier.done(2, 1, 0, "2\tSample Manga #10", false)
            }
        }.start()
    }

    /** Test aid (see [DebugHooks]): fill the Update errors page with sample causes (nothing is saved). */
    fun debugSampleErrors() = nativeDebugSampleErrors()
    fun debugPlayUrl(url: String) = nativeDebugPlayUrl(url)

    private external fun nativeDebugSampleErrors()
    private external fun nativeDebugPlayUrl(url: String)

    @Volatile private var activityForeground = false

    override fun onStart() {
        super.onStart()
        activityForeground = true
    }

    override fun onResume() {
        super.onResume()
        pickingDocument = false
        pipClosedByUser = false
        // "Remove animations" (or the animation scale set to off) can change while the app is away.
        sendReduceMotion()
        // Biometric hardware enrollment or keystore state can change while the app is away.
        nativePrivateCapabilities(canUseBiometrics(), hasPrivateBiometric())
        sendLiveUpdateStatus()
        // A package removed or updated in Android's settings while the app was away.
        onCheckExtensions()
        askForTopRefreshRate()
        (getSystemService(DISPLAY_SERVICE) as? DisplayManager)?.registerDisplayListener(displayListener, main)
        val pendingApk = pendingInstallApk
        if (pendingApk != null && AppUpdater.canInstall(this)) {
            pendingInstallApk = null
            if (pendingApk.isFile) {
                nativeAppUpdateNews(2, false, 0L, 0L, "")
                addonPool.execute {
                    when (val res = AppUpdater.installApk(this, pendingApk)) {
                        AppUpdater.InstallResult.SessionCommitted -> {}
                        AppUpdater.InstallResult.NeedsPermission -> pendingInstallApk = pendingApk
                        is AppUpdater.InstallResult.Error ->
                            nativeAppUpdateNews(5, false, 0L, 0L, res.message)
                    }
                }
            }
        }
    }

    override fun onPause() {
        super.onPause()
        onSetUiLayerVisible(true)
        (getSystemService(DISPLAY_SERVICE) as? DisplayManager)?.unregisterDisplayListener(displayListener)
    }

    // Folding or unfolding the phone changes the screen and its list of modes.
    private val displayListener = object : DisplayManager.DisplayListener {
        override fun onDisplayAdded(displayId: Int) {}
        override fun onDisplayRemoved(displayId: Int) {}
        override fun onDisplayChanged(displayId: Int) = askForTopRefreshRate()
    }

    /**
     * Asks the system to run the screen at its fastest refresh rate (at the size it has now)
     * while the app is in front, so an adaptive screen does not slow down in the middle or at the
     * end of a glide. Nothing is drawn when nothing moves, so the faster mode costs nothing
     * at rest. The picture's own vote for the rate goes to the drawing side.
     */
    private var vsyncPosted = false

    /**
     * The drawing thread asks for the next refresh's frame time while something glides; the answer is
     * the display's own time for that frame, which steps every glide and spring evenly. One request
     * at a time, and nothing is asked for at rest.
     */
    fun onRequestVsync() {
        main.post { postVsync() }
    }

    private fun postVsync() {
        if (vsyncPosted) return
        vsyncPosted = true
        Choreographer.getInstance().postFrameCallback { ns ->
            vsyncPosted = false
            // The next refresh is asked for at once (before the picture is drawn), so no refresh
            // is missed; the chain ends when the drawing side has nothing moving.
            if (nativeVsync(ns)) postVsync()
        }
    }

    private var lastDisplayRateKey: Triple<Int, Int, Int>? = null

    private fun askForTopRefreshRate() {
        try {
            @Suppress("DEPRECATION")
            val d = windowManager.defaultDisplay ?: return
            val cur = d.mode
            val all = d.supportedModes.map { ScreenMode(it.modeId, it.physicalWidth, it.physicalHeight, it.refreshRate) }
            val now = ScreenMode(cur.modeId, cur.physicalWidth, cur.physicalHeight, cur.refreshRate)
            val best = DisplayModes.fastest(now, all)
            // On Android 11+ (API 30+), ANativeWindow_setFrameRate handles interactive 120 Hz voting
            // and idle release; pinning preferredDisplayModeId overrides ARR/LTPO and traps panels
            // at 120–144 Hz Exact even when stationary. Only pin preferredDisplayModeId on API < 30.
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
                val lp = window.attributes
                if (lp.preferredDisplayModeId != best.id) {
                    lp.preferredDisplayModeId = best.id
                    window.attributes = lp
                }
            }
            // Cap adaptive UI voting at 120 Hz unless the system is already running faster (avoids
            // forcing 144 Hz gaming overdrive on LTPO phones while keeping full 120 Hz scrolling).
            val targetHz = cur.refreshRate.coerceAtLeast(best.hz.coerceAtMost(120f))
            val key = Triple(cur.physicalWidth, cur.physicalHeight, (targetHz * 10f).toInt())
            if (key != lastDisplayRateKey) {
                lastDisplayRateKey = key
                nativeDisplayRate(targetHz)
            }
        } catch (e: Exception) {
            Log.w("HoloManga", "refresh rate request failed", e)
        }
    }

    override fun onStop() {
        activityForeground = false
        super.onStop()
        if (pipClosedByUser) {
            // The picture-in-picture window was dismissed: leave the player (saves the spot, stops audio).
            pipClosedByUser = false
            nativeClosePlayer()
        } else if (!isChangingConfigurations && playerScreenOn && (Build.VERSION.SDK_INT < 24 || !isInPictureInPictureMode)) {
            playerKeepsScreenOn = false
            syncKeepScreenOn()
            nativeHoloFocus(1, 1.0f)
        } else if (!isChangingConfigurations && (Build.VERSION.SDK_INT < 24 || !isInPictureInPictureMode)) {
            playerKeepsScreenOn = false
            syncKeepScreenOn()
        }
        if (!biometricPromptActive && !pickingDocument && !isChangingConfigurations) {
            nativeLockPrivateLibrary()
        }
    }

    private fun handleBackupIntent(intent: Intent) {
        if (intent.getBooleanExtra(TranslateNotifier.EXTRA_OPEN, false)) {
            intent.removeExtra(TranslateNotifier.EXTRA_OPEN)
            nativeOpenTranslations()
        }
        val path = intent.getStringExtra("restore_backup")
        if (!path.isNullOrBlank() && File(path).isFile) {
            main.post { showRestoreDestinationDialog(path) }
        }
    }

    // ---- Picture-in-picture and the player screen ----

    @Volatile private var playerScreenOn = false
    private var pipClosedByUser = false
    private var pipPlaying = true
    private var pipVideoW = 16
    private var pipVideoH = 9

    /** How the phone is held, while the player is open: the sensor's angle is in the sideways bands. */
    @Volatile private var heldSideways = false
    private var heldWatch: android.view.OrientationEventListener? = null

    private fun setHeldSidewaysWatch(on: Boolean) {
        heldWatch?.disable()
        heldWatch = null
        heldSideways = false
        if (!on) return
        val w = object : android.view.OrientationEventListener(this) {
            override fun onOrientationChanged(angle: Int) {
                // Flat (-1) says nothing about the sides; keep the last answer.
                if (angle >= 0) heldSideways = angle in 60..120 || angle in 240..300
            }
        }
        if (w.canDetectOrientation()) { w.enable(); heldWatch = w }
    }

    /** The rotate button: sideways (either way, following the phone) or upright, until the player closes. */
    fun onPlayerOrientation(upright: Boolean) {
        main.post {
            if (playerScreenOn) requestedOrientation = PlayerOrientation.lockStep(upright).orientation
        }
    }

    private val pipReceiver = object : android.content.BroadcastReceiver() {
        override fun onReceive(context: android.content.Context?, intent: Intent?) {
            nativePipAction(intent?.getIntExtra("a", 0) ?: 0)
        }
    }

    /** Rust opened (true) or closed (false) the player screen. */
    fun onPlayerScreen(on: Boolean) {
        main.post {
            playerScreenOn = on
            rootLayout.setBackgroundColor(if (on) Color.BLACK else Color.parseColor("#0C0C0C"))
            val autoRotate = android.provider.Settings.System.getInt(contentResolver, android.provider.Settings.System.ACCELEROMETER_ROTATION, 0) == 1
            for (step in PlayerOrientation.steps(on, resources.configuration.smallestScreenWidthDp, autoRotate, heldSideways)) {
                if (step.delayed) {
                    // Only if the player has not been opened again in the meantime.
                    main.postDelayed({ if (playerScreenOn == on) requestedOrientation = step.orientation }, 700)
                } else {
                    requestedOrientation = step.orientation
                }
            }
            setHeldSidewaysWatch(on)
            setSystemBarsHidden(on)
            if (Build.VERSION.SDK_INT >= 31) {
                try { setPictureInPictureParams(pipParams()) } catch (_: Exception) {}
            }
        }
    }

    /** Full screen while the player is open; a swipe from the edge shows the bars for a moment. */
    private fun setSystemBarsHidden(hidden: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) {
            val c = window.insetsController ?: return
            if (hidden) {
                c.systemBarsBehavior = android.view.WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                c.hide(android.view.WindowInsets.Type.systemBars())
            } else {
                c.show(android.view.WindowInsets.Type.systemBars())
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = if (hidden) {
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
            } else {
                View.SYSTEM_UI_FLAG_VISIBLE
            }
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus && playerScreenOn) {
            setSystemBarsHidden(true)
        }
    }

    @androidx.annotation.RequiresApi(26)
    private fun pipAction(icon: Int, title: String, a: Int): android.app.RemoteAction {
        val pi = android.app.PendingIntent.getBroadcast(
            this, 100 + a + 1, Intent(PIP_ACTION).setPackage(packageName).putExtra("a", a),
            android.app.PendingIntent.FLAG_IMMUTABLE or android.app.PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return android.app.RemoteAction(android.graphics.drawable.Icon.createWithResource(this, icon), title, title, pi)
    }

    @androidx.annotation.RequiresApi(26)
    private fun pipParams(): android.app.PictureInPictureParams {
        val ratio = (pipVideoW.toFloat() / pipVideoH.coerceAtLeast(1)).coerceIn(0.42f, 2.39f)
        val b = android.app.PictureInPictureParams.Builder()
            .setAspectRatio(android.util.Rational((ratio * 1000).toInt(), 1000))
            .setActions(listOf(
                pipAction(android.R.drawable.ic_media_rew, "Back", -1),
                if (pipPlaying) pipAction(android.R.drawable.ic_media_pause, "Pause", 0)
                else pipAction(android.R.drawable.ic_media_play, "Play", 0),
                pipAction(android.R.drawable.ic_media_ff, "Forward", 1),
            ))
        if (Build.VERSION.SDK_INT >= 31) b.setAutoEnterEnabled(playerScreenOn).setSeamlessResizeEnabled(true)
        return b.build()
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (playerScreenOn && Build.VERSION.SDK_INT in 26..30 && !isInPictureInPictureMode) {
            try { enterPictureInPictureMode(pipParams()) } catch (_: Exception) {}
        }
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: android.content.res.Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        nativePipMode(isInPictureInPictureMode)
        // Set on entering; coming back full screen (onResume) clears it, so if the
        // activity stops while it is still set, the PiP window was closed.
        if (isInPictureInPictureMode) pipClosedByUser = true
    }

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        nativeBack()
    }

    override fun onDestroy() {
        live = false
        if (activeRef?.get() === this) activeRef = null
        if (::directPlayer.isInitialized) directPlayer.stop(hideOverlay = false)
        glVideoUpscaler?.release()
        glVideoUpscaler = null
        activeDecoderSurface = null
        nativeSurfaceDestroyed()
        ioPool.shutdownNow()
        pagePool.shutdownNow()
        // A library update still running (its service keeps the app alive) needs its workers.
        val keepUpdate = UpdateStopReceiver.run.keepWorkersAfterWindowCloses()
        if (!keepUpdate) updatePool.shutdownNow()
        try { unregisterReceiver(pipReceiver) } catch (_: Exception) {}
        abandonHoloAudioFocus()
        if (!keepUpdate) updateLanes.values.forEach { it.shutdownNow() }
        searchPool.shutdownNow()
        globalSearchPool.shutdownNow()
        globalSearchWorkers.shutdownNow()
        downloadPool.shutdownNow()
        // Nothing of the add-on keeps running once the app is closed (a library update that is
        // still going on may be using it: that one stops it itself when it finishes).
        bleManager?.shutdown()
        bleManager = null
        if (isFinishing && !keepUpdate) TorrentioAddon.stopInBackground()
        super.onDestroy()
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_BLE_PERMS) {
            val action = pendingBleAction
            pendingBleAction = null
            if (grantResults.isNotEmpty() && grantResults.all { it == PackageManager.PERMISSION_GRANTED }) {
                action?.invoke()
            } else {
                nativeBleError("Bluetooth permission denied")
            }
        }
    }

    @Deprecated("Handled for SAF pickers")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_SCAN_QR) {
            when (resultCode) {
                RESULT_OK -> {
                    if (data?.getBooleanExtra(QrScannerActivity.EXTRA_OFFLINE_BACKUP, false) == true) {
                        nativeFinishOfflineQrBackup()
                    } else {
                        val code = data?.getStringExtra(QrScannerActivity.EXTRA_QR_CODE).orEmpty().trim()
                        if (code.isNotEmpty()) nativeQrScanned(code)
                    }
                }
                RESULT_FIRST_USER -> nativeOpenLanCodePrompt()
            }
            return
        }
        pickingDocument = false
        if (resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        when (requestCode) {
            REQ_PICK_FOLDER -> {
                runCatching {
                    contentResolver.takePersistableUriPermission(
                        uri,
                        Intent.FLAG_GRANT_READ_URI_PERMISSION,
                    )
                }
                nativeLocalDirPicked(uri.toString())
            }
            REQ_AUTO_BACKUP_FOLDER -> {
                // Kept across restarts, so the scheduled job can still write there.
                val kept = runCatching {
                    contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
                }.isSuccess
                if (kept) nativeAutoBackupFolderPicked(uri.toString()) else nativeToast(uiText("Android didn't allow saving to that folder"))
            }
            REQ_RESTORE_BACKUP -> {
                val toPrivate = presetRestorePrivate
                ioPool.execute {
                    try {
                        val tmp = File(cacheDir, "restore_import.tachibk")
                        contentResolver.openInputStream(uri)?.use { inp ->
                            tmp.outputStream().use { out -> inp.copyTo(out) }
                        }
                        if (toPrivate) {
                            nativeToast(uiText("Restoring into Private Library..."))
                            nativeRestoreBackup(tmp.absolutePath, true)
                        } else {
                            main.post { showRestoreDestinationDialog(tmp.absolutePath) }
                        }
                    } catch (t: Throwable) {
                        nativeToast(uiText("Restore failed: {error}").replace("{error}", t.message.orEmpty()))
                    }
                }
            }
            REQ_CREATE_BACKUP -> {
                pendingBackupSaveUri = uri
                val isPrivate = pendingBackupPrivate
                val tmp = File(cacheDir, if (isPrivate) "export_private_backup.tachibk" else "export_backup.tachibk")
                ioPool.execute {
                    nativeToast(if (isPrivate) uiText("Creating private .tachibk backup...") else uiText("Creating .tachibk backup..."))
                    nativeCreateBackup(tmp.absolutePath, isPrivate)
                }
            }
        }
    }

    private fun resolveTreePath(raw: String): String {
        // Maps `/tree/primary:Manga` -> `/storage/emulated/0/Manga`
        val idx = raw.indexOf("primary:")
        return if (idx >= 0) {
            "/storage/emulated/0/" + raw.substring(idx + "primary:".length)
        } else {
            ""
        }
    }

    // --- Callbacks invoked from Rust GL thread via JNI ---

    fun onReloadExtensions() {
        ioPool.execute { reloadAndReport() }
    }

    /** Reloads every extension and tells the app which versions are really loaded. */
    private fun reloadAndReport() {
        val json = extHost.reloadExtensions()
        nativeInstalledVersions(extHost.installedVersionsJson())
        nativeSourcesLoaded(json)
    }

    /** Re-reads what is installed; reloads only when it differs from what is loaded. */
    fun onCheckExtensions() {
        ioPool.execute {
            if (extHost.installedChanged()) {
                android.util.Log.i("HoloMangaExt", "installed extensions changed outside the app, reloading")
                reloadAndReport()
            } else {
                nativeInstalledVersions(extHost.installedVersionsJson())
            }
        }
    }

    private val sourceFeedGen = java.util.concurrent.atomic.AtomicLong(0)

    fun onFetchSourceFeed(sourceId: Long, feedKind: Int, query: String, page: Int, filters: String) {
        val gen = if (page <= 1) sourceFeedGen.incrementAndGet() else sourceFeedGen.get()
        searchPool.execute {
            if (sourceFeedGen.get() != gen) return@execute
            try {
                val (json, hasNext, err) = extHost.fetchSourceFeed(sourceId, feedKind, query, page, filters)
                if (sourceFeedGen.get() != gen) return@execute
                nativeSourceFeedLoaded(sourceId, page, json, hasNext, err)
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onFetchSourceFeed($sourceId) crashed", t)
                if (sourceFeedGen.get() == gen) {
                    nativeSourceFeedLoaded(sourceId, page, "[]", false, t.message ?: t.javaClass.simpleName)
                }
            }
        }
    }

    fun onFetchSourceFilters(sourceId: Long) {
        searchPool.execute {
            try {
                nativeSourceFiltersLoaded(sourceId, extHost.sourceFilters(sourceId))
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onFetchSourceFilters($sourceId) crashed", t)
                nativeSourceFiltersLoaded(sourceId, "[]")
            }
        }
    }

    fun onFetchMangaDetails(sourceId: Long, mangaUrl: String, mangaTitle: String) {
        extHost.markMangaDetailsRequested(sourceId, mangaUrl)
        updatePool.execute {
            try {
                val (json, err) = extHost.fetchMangaDetails(sourceId, mangaUrl, mangaTitle)
                nativeMangaDetailsLoaded(json, err)
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onFetchMangaDetails($sourceId) crashed", t)
                nativeMangaDetailsLoaded("{}", t.message ?: t.javaClass.simpleName)
            }
        }
    }

    // Library updates: one line per site, so a slow site never holds up a fast one.
    // ExtensionHost still caps each site at UPDATES_PER_SOURCE requests at a time.
    private val updateLanes = java.util.concurrent.ConcurrentHashMap<Long, java.util.concurrent.ThreadPoolExecutor>()

    private fun updateLane(sourceId: Long) = updateLanes.computeIfAbsent(sourceId) {
        java.util.concurrent.ThreadPoolExecutor(
            ExtensionHost.UPDATES_PER_SOURCE, ExtensionHost.UPDATES_PER_SOURCE,
            30L, java.util.concurrent.TimeUnit.SECONDS,
            java.util.concurrent.LinkedBlockingQueue(),
            bgThreadFactory("update"),
        ).apply { allowCoreThreadTimeOut(true) }
    }

    fun onFetchChapters(sourceId: Long, mangaUrl: String, mangaTitle: String, background: Boolean) {
        // A manga the user opened skips the update queue (the site cap still applies).
        val ticket = extHost.updateTicket()
        (if (background) updateLane(sourceId) else updatePool).execute {
            try {
                val (json, err) = extHost.fetchChapters(sourceId, mangaUrl, mangaTitle, ticket, background)
                nativeChaptersLoaded(sourceId, mangaUrl, json, err)
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onFetchChapters($sourceId) crashed", t)
                nativeChaptersLoaded(sourceId, mangaUrl, "[]", t.message ?: t.javaClass.simpleName)
            }
        }
    }

    fun onFetchPageList(sourceId: Long, chapterUrl: String) {
        val queuedAt = android.os.SystemClock.elapsedRealtime()
        val epoch = readerPageEpoch
        try {
            pagePool.execute(
                ExtensionCalls.PrioritizedTask(0, pageTaskSeq.incrementAndGet(), epoch) {
                    try {
                        if (android.os.SystemClock.elapsedRealtime() - queuedAt >= 30_000L) {
                            throw java.util.concurrent.TimeoutException("The chapter queue took too long")
                        }
                        val (json, err) = extHost.fetchPageList(sourceId, chapterUrl)
                        nativePageListLoaded(sourceId, chapterUrl, json, err)
                    } catch (_: Throwable) {
                        nativePageListLoaded(sourceId, chapterUrl, "[]", uiText("Couldn't load this chapter"))
                    }
                },
            )
        } catch (_: java.util.concurrent.RejectedExecutionException) {
            nativePageListLoaded(sourceId, chapterUrl, "[]", uiText("Couldn't load this chapter"))
        }
    }

    fun onFetchPageImage(sourceId: Long, pageKey: String, pageIndex: Int, pageUrl: String, imageUrl: String) {
        val queuedAt = android.os.SystemClock.elapsedRealtime()
        val epoch = readerPageEpoch
        try {
            // Queue is FIFO within priority 1, matching Rust's [cur, cur+1, cur+2, cur-1, ...] order so Page 1 runs first.
            pagePool.execute(
                ExtensionCalls.PrioritizedTask(1, pageTaskSeq.incrementAndGet(), epoch) {
                    if (epoch != readerPageEpoch) return@PrioritizedTask
                    try {
                        if (android.os.SystemClock.elapsedRealtime() - queuedAt >= 30_000L) {
                            throw java.util.concurrent.TimeoutException("The page queue took too long")
                        }
                        var error = ""
                        val img = extHost.fetchPageImageRgba(
                            sourceId, pageIndex, pageUrl, imageUrl,
                            onProgress = { pct -> nativePageProgress(pageKey, pageIndex, pct) },
                            onError = { msg -> error = msg },
                        )
                        if (epoch != readerPageEpoch) return@PrioritizedTask
                        if (img != null) {
                            nativePageImageLoaded(pageKey, pageIndex, img.first, img.second, img.third)
                        } else {
                            nativePageFailed(pageKey, pageIndex, error.ifEmpty { uiText("Couldn't load this page") })
                        }
                    } catch (_: Throwable) {
                        if (epoch == readerPageEpoch) {
                            nativePageFailed(pageKey, pageIndex, uiText("Couldn't load this page"))
                        }
                    }
                },
            )
        } catch (_: java.util.concurrent.RejectedExecutionException) {
            nativePageFailed(pageKey, pageIndex, uiText("Couldn't load this page"))
        }
    }

    fun onFetchCoverImage(sourceId: Long, coverKey: String, url: String, prefetchOnly: Boolean = false) {
        coverPool.execute {
            val img = extHost.fetchCoverRgba(sourceId, coverKey, url, prefetchOnly)
            if (img != null) {
                nativeCoverLoaded(coverKey, img.first, img.second, img.third)
            } else {
                // Tell the app, so it can try again later instead of waiting forever.
                nativeCoverLoaded(coverKey, 0, 0, ByteArray(0))
            }
        }
    }

    fun onSavePageImage(
        sourceId: Long,
        pageIndex: Int,
        pageUrl: String,
        imageUrl: String,
        suggestedName: String,
        cropX: Float,
        cropY: Float,
        cropW: Float,
        cropH: Float,
    ) {
        ioPool.execute {
            val jsTempPath = imageUrl.removePrefix("file://").takeIf {
                imageUrl.startsWith("file://") && it.contains("/js-pages/save_")
            }
            try {
                val (rawBytes, err) = extHost.fetchPageImageBytes(sourceId, pageIndex, pageUrl, imageUrl)
                if (rawBytes == null || rawBytes.isEmpty()) {
                    nativePageSaved("", err.ifEmpty { uiText("Couldn't save page") })
                    return@execute
                }
                val bytes = if (cropW > 0f && cropH > 0f) {
                    val bmp = android.graphics.BitmapFactory.decodeByteArray(rawBytes, 0, rawBytes.size)
                        ?: run {
                            nativePageSaved("", uiText("Couldn't decode image for cropping"))
                            return@execute
                        }
                    try {
                        val iw = bmp.width
                        val ih = bmp.height
                        val u0 = cropX.coerceIn(0f, 1f)
                        val v0 = cropY.coerceIn(0f, 1f)
                        val u1 = (u0 + cropW.coerceIn(0f, 1f)).coerceIn(0f, 1f)
                        val v1 = (v0 + cropH.coerceIn(0f, 1f)).coerceIn(0f, 1f)
                        val px = kotlin.math.floor((u0 * iw).toDouble()).toInt().coerceIn(0, (iw - 1).coerceAtLeast(0))
                        val py = kotlin.math.floor((v0 * ih).toDouble()).toInt().coerceIn(0, (ih - 1).coerceAtLeast(0))
                        val px2 = kotlin.math.ceil((u1 * iw).toDouble()).toInt().coerceIn(px + 1, iw.coerceAtLeast(1))
                        val py2 = kotlin.math.ceil((v1 * ih).toDouble()).toInt().coerceIn(py + 1, ih.coerceAtLeast(1))
                        val cropped = android.graphics.Bitmap.createBitmap(bmp, px, py, (px2 - px).coerceAtLeast(1), (py2 - py).coerceAtLeast(1))
                        try {
                            val out = java.io.ByteArrayOutputStream()
                            cropped.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, out)
                            out.toByteArray()
                        } finally {
                            if (cropped !== bmp) cropped.recycle()
                        }
                    } finally {
                        bmp.recycle()
                    }
                } else {
                    rawBytes
                }
                val (ext, mime) = detectPageImageFormat(bytes)
                val stem = suggestedName.ifBlank { "holo_manga_page" }
                if (Build.VERSION.SDK_INT >= 29) {
                    val values = ContentValues().apply {
                        put(MediaStore.Images.Media.DISPLAY_NAME, "$stem.$ext")
                        put(MediaStore.Images.Media.MIME_TYPE, mime)
                        put(MediaStore.Images.Media.RELATIVE_PATH, "${Environment.DIRECTORY_PICTURES}/Holo Manga")
                        put(MediaStore.Images.Media.IS_PENDING, 1)
                    }
                    val resolver = contentResolver
                    val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)
                        ?: run {
                            nativePageSaved("", uiText("Couldn't save page"))
                            return@execute
                        }
                    try {
                        resolver.openOutputStream(uri)?.use { it.write(bytes) }
                            ?: throw java.io.IOException("Failed to open image output stream")
                        values.clear()
                        values.put(MediaStore.Images.Media.IS_PENDING, 0)
                        resolver.update(uri, values, null, null)
                        nativePageSaved("Pictures/Holo Manga", "")
                    } catch (e: Throwable) {
                        runCatching { resolver.delete(uri, null, null) }
                        nativePageSaved("", e.message ?: uiText("Couldn't save page"))
                    }
                } else {
                    val hasStoragePerm = checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
                    val publicDir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES), "Holo Manga")
                    val usePublic = hasStoragePerm && (publicDir.exists() || publicDir.mkdirs()) && publicDir.canWrite()
                    val dir = if (usePublic) publicDir else File(getExternalFilesDir(Environment.DIRECTORY_PICTURES) ?: filesDir, "Holo Manga")
                    if (!dir.exists()) dir.mkdirs()
                    var out = File(dir, "$stem.$ext")
                    var suffix = 2
                    while (out.exists() && suffix <= 9999) {
                        out = File(dir, "${stem}_${suffix}.$ext")
                        suffix++
                    }
                    out.writeBytes(bytes)
                    if (usePublic) {
                        MediaScannerConnection.scanFile(this, arrayOf(out.absolutePath), arrayOf(mime), null)
                    }
                    nativePageSaved("Pictures/Holo Manga", "")
                }
            } catch (e: Throwable) {
                nativePageSaved("", e.message ?: uiText("Couldn't save page"))
            } finally {
                if (jsTempPath != null) runCatching { File(jsTempPath).delete() }
            }
        }
    }

    fun onSaveVideoClipFile(tmpPath: String, suggestedName: String, ext: String) {
        ioPool.execute {
            val srcFile = File(tmpPath)
            try {
                if (!srcFile.isFile || srcFile.length() <= 0L) {
                    Log.w("HoloClip", "empty clip temp file: $tmpPath")
                    nativeClipSaved("", uiText("Clip file is empty"))
                    return@execute
                }
                val cleanExt = if (ext.equals("mkv", ignoreCase = true)) "mkv" else "mp4"
                val mime = if (cleanExt == "mkv") "video/x-matroska" else "video/mp4"
                val rawStem = suggestedName.replace(Regex("[^A-Za-z0-9._-]+"), "_").trim('_', '.')
                val stem = rawStem.take(80).ifBlank { "holo_clip" }
                if (Build.VERSION.SDK_INT >= 29) {
                    val resolver = contentResolver
                    val values = ContentValues().apply {
                        put(MediaStore.Video.Media.DISPLAY_NAME, "$stem.$cleanExt")
                        put(MediaStore.Video.Media.MIME_TYPE, mime)
                        put(MediaStore.Video.Media.RELATIVE_PATH, "${Environment.DIRECTORY_MOVIES}/Holo Manga")
                        put(MediaStore.Video.Media.IS_PENDING, 1)
                    }
                    var place = "Movies/Holo Manga"
                    var uri = runCatching { resolver.insert(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values) }.getOrNull()
                    if (uri == null && cleanExt == "mkv") {
                        // Some Android ROMs reject video/x-matroska in MediaStore.Video; save to Downloads instead.
                        val dlValues = ContentValues().apply {
                            put(MediaStore.MediaColumns.DISPLAY_NAME, "$stem.$cleanExt")
                            put(MediaStore.MediaColumns.MIME_TYPE, mime)
                            put(MediaStore.MediaColumns.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/Holo Manga")
                            put(MediaStore.MediaColumns.IS_PENDING, 1)
                        }
                        uri = runCatching { resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, dlValues) }.getOrNull()
                        if (uri != null) place = "Download/Holo Manga"
                    }
                    if (uri == null) {
                        Log.w("HoloClip", "MediaStore insert returned null for $stem.$cleanExt ($mime)")
                        nativeClipSaved("", uiText("Couldn't save clip"))
                        return@execute
                    }
                    try {
                        resolver.openOutputStream(uri)?.use { out ->
                            srcFile.inputStream().use { inp -> inp.copyTo(out, 64 * 1024) }
                        } ?: throw java.io.IOException("Failed to open video output stream")
                        val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                        resolver.update(uri, done, null, null)
                        Log.i("HoloClip", "Saved clip $stem.$cleanExt (${srcFile.length()} B) to $place")
                        nativeClipSaved(place, "")
                    } catch (e: Throwable) {
                        Log.w("HoloClip", "Failed writing clip to MediaStore: ${e.message}")
                        runCatching { resolver.delete(uri, null, null) }
                        nativeClipSaved("", e.message ?: uiText("Couldn't save clip"))
                    }
                } else {
                    val hasStoragePerm = checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED
                    val publicDir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MOVIES), "Holo Manga")
                    val usePublic = hasStoragePerm && (publicDir.exists() || publicDir.mkdirs()) && publicDir.canWrite()
                    val dir = if (usePublic) publicDir else File(getExternalFilesDir(Environment.DIRECTORY_MOVIES) ?: filesDir, "Holo Manga")
                    if (!dir.exists()) dir.mkdirs()
                    var out = File(dir, "$stem.$cleanExt")
                    var suffix = 2
                    while (out.exists() && suffix <= 9999) {
                        out = File(dir, "${stem}_${suffix}.$cleanExt")
                        suffix++
                    }
                    srcFile.inputStream().use { inp -> out.outputStream().use { o -> inp.copyTo(o, 64 * 1024) } }
                    if (usePublic) {
                        MediaScannerConnection.scanFile(this, arrayOf(out.absolutePath), arrayOf(mime), null)
                    }
                    Log.i("HoloClip", "Saved clip ${out.name} (${out.length()} B) to ${dir.absolutePath}")
                    nativeClipSaved("Movies/Holo Manga", "")
                }
            } catch (e: Throwable) {
                Log.w("HoloClip", "Clip save failed: ${e.message}")
                nativeClipSaved("", e.message ?: uiText("Couldn't save clip"))
            } finally {
                runCatching { srcFile.delete() }
            }
        }
    }

    private fun detectPageImageFormat(bytes: ByteArray): Pair<String, String> {
        if (bytes.size >= 8 && bytes[0] == 0x89.toByte() && bytes[1] == 0x50.toByte() && bytes[2] == 0x4E.toByte() && bytes[3] == 0x47.toByte()) {
            return "png" to "image/png"
        }
        if (bytes.size >= 3 && bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte()) {
            return "jpg" to "image/jpeg"
        }
        if (bytes.size >= 12 &&
            bytes[0] == 0x52.toByte() && bytes[1] == 0x49.toByte() && bytes[2] == 0x46.toByte() && bytes[3] == 0x46.toByte() &&
            bytes[8] == 0x57.toByte() && bytes[9] == 0x45.toByte() && bytes[10] == 0x42.toByte() && bytes[11] == 0x50.toByte()
        ) {
            return "webp" to "image/webp"
        }
        if (bytes.size >= 6 && bytes[0] == 0x47.toByte() && bytes[1] == 0x49.toByte() && bytes[2] == 0x46.toByte()) {
            return "gif" to "image/gif"
        }
        if (bytes.size >= 12 && bytes[4] == 0x66.toByte() && bytes[5] == 0x74.toByte() && bytes[6] == 0x79.toByte() && bytes[7] == 0x70.toByte()) {
            return "avif" to "image/avif"
        }
        if (bytes.size >= 2 && bytes[0] == 0x42.toByte() && bytes[1] == 0x4D.toByte()) {
            return "bmp" to "image/bmp"
        }
        return "png" to "image/png"
    }

    fun onLibraryUpdateProgress(done: Int, total: Int, title: String, anime: Boolean) {
        if (done == 0 && total > 0) {
            extHost.resetUpdateBreakers()
        }
        main.post {
            libraryNotifier.progress(done, total, title, anime)
            UpdateStopReceiver.stopEngine = { nativeStopLibraryCheck() }
            // Only promote to a dataSync foreground service when the Activity is actively in the foreground;
            // scheduled background JobService runs while the Activity is stopped must never start a dataSync FGS.
            if (activityForeground && UpdateStopReceiver.run.progress(done, total) == UpdateRun.Step.START_SERVICE) {
                UpdateService.start(applicationContext)
            }
        }
    }

    fun onTranslateNotice(chapterId: Long, title: String, text: String, active: Boolean, done: Int, total: Int) {
        main.post { translateNotifier.show(chapterId, title, text, active, done, total) }
    }

    fun onTranslateNoticeGone(chapterId: Long) {
        main.post { translateNotifier.gone(chapterId) }
    }

    fun onLibraryUpdateDone(newChapters: Int, updatedManga: Int, failed: Int, titles: String, anime: Boolean, noConnection: Boolean, unreached: Int, total: Int, stopped: Boolean, checked: Int) {
        main.post {
            // The service goes first, so its notification is gone before the summary is posted.
            UpdateStopReceiver.stopEngine = null
            if (UpdateStopReceiver.run.finished() == UpdateRun.Step.STOP_SERVICE) UpdateService.stop(applicationContext)
            libraryNotifier.done(newChapters, updatedManga, failed, titles, anime, noConnection, unreached, total, stopped, checked)
        }
    }

    fun onSetSecureDns(mode: Int, provider: Int) = SecureDns.set(SecureDnsMode.of(mode), SecureDnsProvider.of(provider))

    fun onStopLibraryFetch() {
        extHost.stopUpdates()
        updateLanes.values.forEach { it.queue.clear() }
    }

    /** A sign-in page or an entry on a list site, in the real browser (never the in-app one, never logged). */
    fun onOpenInBrowser(url: String) {
        main.post {
            if (biometricPromptActive) return@post
            try {
                startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE))
            } catch (_: Throwable) {
                nativeToast(uiText("Could not open the browser"))
            }
        }
    }

    fun onScheduleTrackingJob(on: Boolean) {
        ioPool.execute { TrackingJob.schedule(applicationContext, on) }
    }

    fun onTrackingIdle(retry: Boolean) = TrackingJob.idle(retry)

    private external fun nativeTrackerReturn(url: String)

    private external fun nativeDeepLink(url: String)

    fun onScheduleAutoBackup(hours: Int, folder: String, keep: Int) {
        AutoBackup.schedule(applicationContext, hours, folder, keep)
    }

    fun onPickAutoBackupFolder() {
        main.post {
            if (biometricPromptActive) return@post
            try {
                pickingDocument = true
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
                    addFlags(Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
                }
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_AUTO_BACKUP_FOLDER)
            } catch (_: Throwable) {
                pickingDocument = false
                nativeToast(uiText("Cannot open folder picker"))
            }
        }
    }

    fun onScheduleAutoUpdate(hours: Int, wifiOnly: Boolean, charging: Boolean) {
        ioPool.execute { AutoUpdate.schedule(applicationContext, hours, wifiOnly, charging) }
    }

    fun onSyncAiringAlerts(json: String) {
        ioPool.execute { AiringAlertScheduler.sync(applicationContext, json) }
    }

    /** Test aid (debuggable builds only, see [DebugHooks]): posts a sample anime airing countdown. */
    fun debugSampleAiringAlert() {
        if (!isDebuggableBuild()) return
        val nowSec = System.currentTimeMillis() / 1000L
        val sample = AiringAlertScheduler.Alert(
            mangaId = 1L,
            anilistId = 154587L,
            title = "Frieren: Beyond Journey's End",
            episode = 7,
            airingAtSec = nowSec + 15 * 60L,
            leadMins = 30,
        )
        main.post { AiringAlertScheduler.showNotification(this, sample) }
    }

    private fun sendLiveUpdateStatus() {
        val supported = Build.VERSION.SDK_INT >= 36
        val enabled = if (supported) {
            runCatching {
                (getSystemService(NOTIFICATION_SERVICE) as NotificationManager).canPostPromotedNotifications()
            }.getOrDefault(false)
        } else {
            false
        }
        nativeLiveUpdateStatus(supported, enabled)
    }

    fun onOpenLiveUpdateSettings() {
        main.post {
            val primary = if (Build.VERSION.SDK_INT >= 36) {
                Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_PROMOTION_SETTINGS)
                    .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, packageName)
            } else {
                null
            }
            val fallback = Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, packageName)
            try {
                startActivity(primary ?: fallback)
            } catch (_: Throwable) {
                runCatching { startActivity(fallback) }
                    .onFailure { nativeToast(uiText("Cannot open notification settings")) }
            }
        }
    }

    fun onAutoUpdateFinished(retry: Boolean) = AutoUpdate.finished(retry)

    fun onFetchRepoIndex(repoUrl: String) {
        ioPool.execute {
            try {
                val (json, err) = extHost.fetchRepoIndex(repoUrl)
                nativeRepoIndexLoaded(repoUrl, json, err)
                // The list's own details (name, website, signing key), kept so backups restore in
                // Mihon and Aniyomi.
                extHost.fetchText(repoMetaUrl(repoUrl))?.let { nativeRepoMetaLoaded(repoUrl, it) }
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onFetchRepoIndex($repoUrl) crashed", t)
                nativeRepoIndexLoaded(repoUrl, "[]", t.message ?: t.javaClass.simpleName)
            }
        }
    }

    fun onInstallExtension(apkUrl: String, pkgName: String) {
        ioPool.execute {
            try {
                val (ok, msg) = extHost.installPrivateExtension(apkUrl, pkgName)
                if (!ok) {
                    android.util.Log.w("HoloMangaExt", "install $pkgName failed: $msg")
                    nativeExtensionInstalled(pkgName, false, msg)
                    return@execute
                }
                // Say "installed" only once the reloaded list really carries the file's version.
                val want = msg.toLongOrNull()
                reloadAndReport()
                val now = extHost.installedVersionOf(pkgName)
                android.util.Log.i("HoloMangaExt", "install $pkgName: file carries $want, now in use $now")
                if (now != null && want != null && now == want) {
                    nativeExtensionInstalled(pkgName, true, now.toString())
                } else {
                    nativeExtensionInstalled(pkgName, false, "the new copy was saved but ${if (now == null) extHost.notLoadedWhy(pkgName) else "version code $now is still the one in use"}")
                }
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onInstallExtension($pkgName) crashed", t)
                nativeExtensionInstalled(pkgName, false, t.message ?: t.javaClass.simpleName)
            }
        }
    }

    fun onRemoveExtension(pkgName: String) {
        ioPool.execute {
            try {
                val (ok, msg) = extHost.removePrivateExtension(pkgName)
                android.util.Log.i("HoloMangaExt", "remove $pkgName: ok=$ok $msg")
                if (ok) reloadAndReport()
                nativeExtensionRemoved(pkgName, ok, msg)
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onRemoveExtension($pkgName) crashed", t)
                nativeExtensionRemoved(pkgName, false, t.message ?: t.javaClass.simpleName)
            }
        }
    }

    // ---- Anime player ----

    /**
     * Opening an episode never waits forever: each step runs on its own thread
     * (so a stuck one cannot hold up a retry) and gives up after [EPISODE_STEP_S]
     * seconds with a message, after writing down where it was stuck.
     */
    private val openPool = Executors.newCachedThreadPool(bgThreadFactory("open"))

    private fun <T> withDeadline(what: String, timedOut: T, limitS: Long = EPISODE_STEP_S, block: () -> T): T {
        val job = openPool.submit(java.util.concurrent.Callable { block() })
        return try {
            job.get(limitS, java.util.concurrent.TimeUnit.SECONDS)
        } catch (e: java.util.concurrent.TimeoutException) {
            android.util.Log.w("HoloMangaExt", "$what got no answer in ${limitS}s; stuck here:")
            logStuckThreads()
            job.cancel(true)
            timedOut
        } catch (e: java.util.concurrent.ExecutionException) {
            throw e.cause ?: e
        }
    }

    /** [withDeadline] with the patience rule: a slow site gets one longer wait and one more try before the message. */
    private fun <T> withPatience(what: String, timedOut: T, normalS: Long = EPISODE_STEP_S, block: () -> T): T {
        val waits = Patience.waitsS(normalS)
        for ((i, w) in waits.withIndex()) {
            val t0 = android.os.SystemClock.elapsedRealtime()
            val r = withDeadline(what, timedOut, w, block)
            android.util.Log.i("HoloMangaExt", "$what: try ${i + 1} ${if (r === timedOut) "gave up" else "answered"} after ${android.os.SystemClock.elapsedRealtime() - t0} ms")
            if (r !== timedOut || i == waits.lastIndex) return r
            android.util.Log.i("HoloMangaExt", "$what: trying once more")
        }
        return timedOut
    }

    /** Logs the threads that are inside network or extension code. */
    private fun logStuckThreads() {
        for ((t, stack) in Thread.getAllStackTraces()) {
            val ours = stack.any {
                it.className.startsWith("okhttp3") || it.className.startsWith("eu.kanade") ||
                    it.className.contains("animeextension") || it.className.startsWith("dev.mangareader")
            }
            if (!ours || t == Thread.currentThread()) continue
            val frames = stack.take(18).joinToString(" < ") { "${it.className.substringAfterLast('.')}.${it.methodName}:${it.lineNumber}" }
            android.util.Log.w("HoloMangaExt", "  ${t.name} [${t.state}]: $frames")
        }
    }

    fun onFetchVideos(sourceId: Long, episodeUrl: String) {
        openPool.execute {
            try {
                val (json, err) = withPatience("Loading the episode's servers", Pair("[]", uiText("The site did not answer. Try again.")), TorrentioRoute.videosWaitS(sourceId, EPISODE_STEP_S)) {
                    extHost.fetchVideos(sourceId, episodeUrl)
                }
                nativeVideosLoaded(json, err)
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onFetchVideos($sourceId) crashed", t)
                nativeVideosLoaded("[]", t.message ?: t.javaClass.simpleName)
            }
        }
    }

    fun onResolveVideo(token: String) {
        openPool.execute {
            try {
                val (json, err) = withPatience("Getting the video address", Pair("{}", uiText("The site did not answer. Try again.")), TorrentioRoute.resolveWaitS(token, EPISODE_STEP_S)) {
                    extHost.resolveVideo(token)
                }
                nativeVideoResolved(token, json, err)
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onResolveVideo crashed", t)
                nativeVideoResolved(token, "{}", t.message ?: t.javaClass.simpleName)
            }
        }
    }

    private val torrentCalls = TorrentioCalls()

    /** The loading line's numbers from the running add-on (never starts it). */
    fun onPollTorrentStats(hash: String) {
        torrentCalls.run {
            val text = TorrentioRoute.of(this).stats(hash) ?: return@run
            nativeTorrentStats(hash, text)
        }
    }

    /** The add-on's settings the app keeps: sent to it if it runs, and again after each start. */
    fun onTorrentioSettings(json: String) {
        android.util.Log.i("HoloTorrentio", "settings from the app: ${LogSafe.settingsKeys(json)}")
        torrentCalls.run { TorrentioRoute.of(this).settings(json) }
    }

    /** The player closed: a running add-on pauses what it was fetching. */
    fun onCloseTorrent() {
        torrentCalls.close { TorrentioRoute.of(this).closeTorrent() }
    }

    /** Relay that fetches video over HTTP/2 with the extension's headers (no disk cache, no call limit). */
    private val streamProxy by lazy {
        val base = extHost.httpClient()
        StreamProxy(
            base.newBuilder()
                .cache(null)
                .callTimeout(0, java.util.concurrent.TimeUnit.SECONDS)
                .readTimeout(30, java.util.concurrent.TimeUnit.SECONDS)
                .build(),
            java.io.File(cacheDir, "read-ahead"),
            distrust = { host -> SecureDns.dns.distrust(host) },
            hlsCacheFetch = { ep, seg, hdrs ->
                val flat = ArrayList<String>(hdrs.size * 2)
                for ((k, v) in hdrs) {
                    flat.add(k)
                    flat.add(v)
                }
                nativeCloudCacheFetchHlsSegment(ep, seg, flat.toTypedArray())
            },
        )
    }

    private var holoFocusRequest: android.media.AudioFocusRequest? = null
    private var holoPausedForFocus = false
    private var holoNoisyRegistered = false
    private val holoNoisyReceiver = object : android.content.BroadcastReceiver() {
        override fun onReceive(context: android.content.Context?, intent: android.content.Intent?) {
            if (intent?.action == android.media.AudioManager.ACTION_AUDIO_BECOMING_NOISY) {
                holoPausedForFocus = false
                nativeHoloFocus(1, -1f)
            }
        }
    }

    private fun acquireHoloAudioFocus() {
        val am = getSystemService(android.content.Context.AUDIO_SERVICE) as? android.media.AudioManager ?: return
        if (!holoNoisyRegistered) {
            val f = android.content.IntentFilter(android.media.AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            if (Build.VERSION.SDK_INT >= 33) registerReceiver(holoNoisyReceiver, f, RECEIVER_NOT_EXPORTED)
            else @Suppress("UnspecifiedRegisterReceiverFlag") registerReceiver(holoNoisyReceiver, f)
            holoNoisyRegistered = true
        }
        val attrs = android.media.AudioAttributes.Builder()
            .setUsage(android.media.AudioAttributes.USAGE_MEDIA)
            .setContentType(android.media.AudioAttributes.CONTENT_TYPE_MOVIE)
            .build()
        val req = android.media.AudioFocusRequest.Builder(android.media.AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attrs)
            .setOnAudioFocusChangeListener({ change ->
                val action = CallFocusRule.onFocusChange(change, am.mode)
                when (action) {
                    CallFocusRule.Action.KEEP_PLAYING -> {}
                    CallFocusRule.Action.DUCK -> nativeHoloFocus(-1, 0.2f)
                    CallFocusRule.Action.RESTORE -> {
                        val resume = if (holoPausedForFocus) 0 else -1
                        holoPausedForFocus = false
                        nativeHoloFocus(resume, 1.0f)
                    }
                    CallFocusRule.Action.PAUSE -> {
                        holoPausedForFocus = false
                        nativeHoloFocus(1, -1f)
                    }
                    CallFocusRule.Action.PAUSE_UNTIL_BACK -> {
                        holoPausedForFocus = true
                        nativeHoloFocus(1, -1f)
                    }
                }
            }, main)
            .build()
        holoFocusRequest?.let { am.abandonAudioFocusRequest(it) }
        holoFocusRequest = req
        holoPausedForFocus = false
        val granted = am.requestAudioFocus(req) == android.media.AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        if (!CallFocusRule.mayPlay(granted, am.mode)) {
            nativeHoloFocus(1, -1f)
        }
    }

    private fun abandonHoloAudioFocus() {
        holoPausedForFocus = false
        if (holoNoisyRegistered) {
            try { unregisterReceiver(holoNoisyReceiver) } catch (_: Exception) {}
            holoNoisyRegistered = false
        }
        val am = getSystemService(android.content.Context.AUDIO_SERVICE) as? android.media.AudioManager
        holoFocusRequest?.let { am?.abandonAudioFocusRequest(it) }
        holoFocusRequest = null
    }

    private fun debugSysProp(name: String): String {
        if (!isDebuggableBuild()) return ""
        return try {
            val cls = Class.forName("android.os.SystemProperties")
            val get = cls.getMethod("get", String::class.java, String::class.java)
            (get.invoke(null, name, "") as? String)?.trim() ?: ""
        } catch (_: Throwable) {
            ""
        }
    }

    private fun failoverToHoloPlayer(
        url: String,
        headers: Map<String, String>,
        resumeMs: Long,
        startPaused: Boolean,
        speed: Float,
        audioJson: String,
    ) {
        nativeDirectActive(false)
        onSetUiLayerVisible(true)
        val gen = playGen.get()
        if (TorrentioRoute.of(this).ownsUrl(url) || !(url.startsWith("http://") || url.startsWith("https://"))) {
            nativeHoloPlay(url, resumeMs, "[]", startPaused, speed)
            return
        }
        val audioPairs = try {
            val a = org.json.JSONArray(audioJson)
            (0 until a.length()).mapNotNull { i ->
                val o = a.getJSONObject(i)
                val u = o.optString("url", "")
                if (u.startsWith("http://") || u.startsWith("https://")) u to o.optString("lang", "") else null
            }
        } catch (_: Exception) { emptyList() }
        val audioList = audioPairs.map { it.first }
        openPool.execute {
            val group = streamProxy.prepareGroup(url, audioList, headers)
            val prepared = group.picture
            if (playGen.get() != gen) return@execute
            if (prepared.problem != null) { nativePlaybackError(prepared.problem); return@execute }
            val outAudio = org.json.JSONArray()
            group.sound.forEachIndexed { idx, s ->
                outAudio.put(org.json.JSONObject().put("url", s.target).put("lang", audioPairs.getOrNull(idx)?.second ?: ""))
            }
            nativeHoloPlay(prepared.target, resumeMs, outAudio.toString(), startPaused, speed)
        }
    }

    fun onPlayVideo(url: String, headersJson: String, resumeMs: Long, title: String, audioJson: String, allowDirect: Boolean) {
        val gen = playGen.incrementAndGet()
        main.post {
            directPlayer.stop(hideOverlay = false)
            playerKeepsScreenOn = true
            syncKeepScreenOn()
            acquireHoloAudioFocus()
        }
        val headers = HashMap<String, String>()
        try {
            val o = org.json.JSONObject(headersJson)
            for (k in o.keys()) headers[k] = o.getString(k)
        } catch (_: Exception) {}
        val audioPairs = try {
            val a = org.json.JSONArray(audioJson)
            (0 until a.length()).mapNotNull { i ->
                val o = a.getJSONObject(i)
                val u = o.optString("url", "")
                if (u.startsWith("http://") || u.startsWith("https://")) u to o.optString("lang", "") else null
            }
        } catch (_: Exception) { emptyList() }
        val noDirectMp = debugSysProp("debug.holo.no_direct_mp") == "1"
        if (DirectMediaRules.isEligible(url, audioPairs.size, allowDirect, null, disabledForDebug = noDirectMp)) {
            Log.i("HoloDirectMP", "routing to direct MediaPlayer: ${url.take(120)}")
            nativeDirectActive(true)
            main.post {
                if (playGen.get() != gen) return@post
                if (videoSurfaceView.visibility != View.VISIBLE) {
                    videoSurfaceView.visibility = View.VISIBLE
                }
                directPlayer.start(url, headers, resumeMs, startPaused = false, initialSpeed = 1.0f, audioJson = audioJson)
            }
            reportPlayerLevels()
            return
        }
        nativeDirectActive(false)
        // The add-on's own address (this phone, no relay needed) is played as it is.
        if (TorrentioRoute.of(this).ownsUrl(url) || !(url.startsWith("http://") || url.startsWith("https://"))) {
            nativeHoloPlay(url, resumeMs, "[]", false, 1.0f)
        } else {
            val audioList = audioPairs.map { it.first }
            // The relay looks at what the site answers first (this waits on the network): off the main thread.
            openPool.execute {
                // One group: the picture and its sound playlists are opened together, so none wipes another.
                // A sound playlist the proxy can't prepare is left out: the picture still plays.
                val group = streamProxy.prepareGroup(url, audioList, headers)
                val prepared = group.picture
                if (playGen.get() != gen) return@execute // the player was left meanwhile
                if (prepared.problem != null) { nativePlaybackError(prepared.problem); return@execute }
                val outAudio = org.json.JSONArray()
                group.sound.forEachIndexed { idx, s ->
                    outAudio.put(org.json.JSONObject().put("url", s.target).put("lang", audioPairs.getOrNull(idx)?.second ?: ""))
                }
                nativeHoloPlay(prepared.target, resumeMs, outAudio.toString(), false, 1.0f)
            }
        }
        reportPlayerLevels()
    }

    fun onDirectPause(paused: Boolean) {
        main.post { directPlayer.pause(paused) }
    }

    fun onDirectSeek(ms: Long) {
        main.post { directPlayer.seekTo(ms) }
    }

    fun onDirectSpeed(speed: Float) {
        main.post { directPlayer.setSpeed(speed) }
    }

    fun onDirectFocus(paused: Int, volume: Float) {
        main.post {
            if (volume >= 0f) directPlayer.setVolume(volume)
            if (paused == 0) directPlayer.pause(false) else if (paused == 1) directPlayer.pause(true)
        }
    }

    fun onDirectSelectTrack(isSub: Boolean, id: Long) {
        main.post { directPlayer.selectTrack(isSub, id) }
    }

    fun onDirectOsdVisible(visible: Boolean) {
        main.post { directPlayer.setOsdVisible(visible) }
    }

    fun onDirectSubtitle(subGen: Long, text: String) {
        main.post { directPlayer.setSubtitle(subGen, text) }
    }

    fun onDirectFailover() {
        main.post { directPlayer.failoverNow("upscaler or smooth motion enabled") }
    }

    /** Downloads a subtitle file with the video's headers (and the app's cookies). */
    fun onFetchSubtitle(url: String, headersJson: String) {
        openPool.execute {
            var text = ""
            var err = ""
            try {
                val b = okhttp3.Request.Builder().url(url)
                try {
                    val o = org.json.JSONObject(headersJson)
                    for (k in o.keys()) b.header(k, o.getString(k))
                } catch (_: Exception) {}
                extHost.httpClient().newCall(b.build()).execute().use { r ->
                    if (!r.isSuccessful) {
                        err = "HTTP ${r.code}"
                    } else {
                        val body = r.body
                        if (body.contentLength() > 8L * 1024 * 1024) err = "file too large" else text = body.string()
                    }
                }
            } catch (e: Exception) {
                err = e.message ?: e.javaClass.simpleName
            }
            nativeSubtitleLoaded(url, text, err)
        }
    }

    fun onLoadHoster(token: String) {
        openPool.execute {
            try {
                val (json, err) = withPatience("Loading a server", Pair("[]", uiText("The site did not answer. Try again."))) { extHost.loadHoster(token) }
                nativeHosterLoaded(token, json, err)
            } catch (t: Throwable) {
                android.util.Log.e("HoloMangaExt", "onLoadHoster crashed", t)
                nativeHosterLoaded(token, "[]", t.message ?: t.javaClass.simpleName)
            }
        }
    }

    /** Tells the app whether the phone asks for no animations (its animation scale is off). */
    private fun sendReduceMotion() {
        val off = android.provider.Settings.Global.getFloat(contentResolver, android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f ||
            android.provider.Settings.Global.getFloat(contentResolver, android.provider.Settings.Global.TRANSITION_ANIMATION_SCALE, 1f) == 0f
        nativeSetReduceMotion(off)
    }

    /** Tells the app whether the phone is in dark mode, and which language it speaks. */
    private fun sendSystemLook(c: android.content.res.Configuration) {
        val dark = (c.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
            android.content.res.Configuration.UI_MODE_NIGHT_YES
        val lang = if (Build.VERSION.SDK_INT >= 24) c.locales.get(0).language else @Suppress("DEPRECATION") c.locale.language
        nativeSetSystemLook(dark, lang)
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        sendSystemLook(newConfig)
    }

    /** The typing box's text, hint and cursor colours follow the drawn look (0xRRGGBB each). */
    fun onSetSearchInk(text: Int, hint: Int) {
        main.post {
            val t = 0xFF000000.toInt() or text
            inlineSearch.setTextColor(t)
            inlineSearch.setHintTextColor(0xFF000000.toInt() or hint)
            if (Build.VERSION.SDK_INT >= 29) {
                inlineSearch.textCursorDrawable?.setTint(t)
            }
            inlineSearch.highlightColor = (0x55000000 or (text and 0xFFFFFF))
        }
    }

    /** Dark icons on the status and navigation bars while the app draws a light look; light icons otherwise. */
    fun onSetSystemBars(dark: Boolean) {
        main.post {
            if (Build.VERSION.SDK_INT >= 30) {
                val m = android.view.WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                    android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
                window.insetsController?.setSystemBarsAppearance(if (dark) 0 else m, m)
            } else {
                @Suppress("DEPRECATION")
                var f = window.decorView.systemUiVisibility
                var bits = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                if (Build.VERSION.SDK_INT >= 26) bits = bits or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
                f = if (dark) f and bits.inv() else f or bits
                @Suppress("DEPRECATION")
                window.decorView.systemUiVisibility = f
            }
        }
    }

    /** Window brightness only (the phone's own setting is left alone); 0..1. */
    fun onSetBrightness(frac: Float) {
        main.post {
            val lp = window.attributes
            lp.screenBrightness = frac.coerceIn(0.01f, 1f)
            window.attributes = lp
        }
    }

    fun onSetVolume(frac: Float) {
        val am = getSystemService(AUDIO_SERVICE) as android.media.AudioManager
        val max = am.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC)
        val v = Math.round(frac.coerceIn(0f, 1f) * max)
        am.setStreamVolume(android.media.AudioManager.STREAM_MUSIC, v, 0)
    }

    /** Tells Rust where volume and brightness start, so drags begin from there. */
    private fun reportPlayerLevels() {
        main.post {
            val am = getSystemService(AUDIO_SERVICE) as android.media.AudioManager
            val max = am.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC).coerceAtLeast(1)
            val vol = am.getStreamVolume(android.media.AudioManager.STREAM_MUSIC).toFloat() / max
            var bright = window.attributes.screenBrightness
            if (bright < 0f) {
                bright = try {
                    android.provider.Settings.System.getInt(contentResolver, android.provider.Settings.System.SCREEN_BRIGHTNESS) / 255f
                } catch (_: Exception) { 0.5f }
            }
            nativePlayerLevels(vol, bright.coerceIn(0f, 1f))
        }
    }

    private val playGen = java.util.concurrent.atomic.AtomicInteger()

    fun onStopPlayer() {
        playGen.incrementAndGet()
        streamProxy.clear()
        TorrentioAddon.playerClosed()
        main.post {
            directPlayer.stop(hideOverlay = true)
            abandonHoloAudioFocus()
            val lp = window.attributes
            if (lp.screenBrightness >= 0f) {
                lp.screenBrightness = android.view.WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
                window.attributes = lp
            }
            playerKeepsScreenOn = false
            syncKeepScreenOn()
        }
    }

    private fun syncKeepScreenOn() {
        val keep = readerKeepsScreenOn || playerKeepsScreenOn
        if (keep) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    fun onSetPlayerKeepScreenOn(on: Boolean) {
        if (playerKeepsScreenOn == on) return
        playerKeepsScreenOn = on
        main.post { syncKeepScreenOn() }
    }

    private fun applyVideoOverlayLayout() {
        val rootW = rootLayout.width.takeIf { it > 0 } ?: resources.displayMetrics.widthPixels
        val rootH = rootLayout.height.takeIf { it > 0 } ?: resources.displayMetrics.heightPixels
        if (rootW <= 0 || rootH <= 0) return
        val (fitW, fitH) = if (videoOverlayW > 0 && videoOverlayH > 0) {
            val scale = minOf(rootW.toFloat() / videoOverlayW.toFloat(), rootH.toFloat() / videoOverlayH.toFloat())
            Pair(
                (videoOverlayW * scale).toInt().coerceIn(2, rootW),
                (videoOverlayH * scale).toInt().coerceIn(2, rootH),
            )
        } else {
            Pair(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
        }
        val cur = videoSurfaceView.layoutParams as? FrameLayout.LayoutParams
        if (cur == null || cur.width != fitW || cur.height != fitH || cur.gravity != Gravity.CENTER) {
            videoSurfaceView.layoutParams = FrameLayout.LayoutParams(fitW, fitH, Gravity.CENTER)
        }
    }

    private fun collectSupportedRefreshRates(): List<Float> {
        val rates = LinkedHashSet<Float>()
        try {
            @Suppress("DEPRECATION")
            val d = windowManager.defaultDisplay ?: return emptyList()
            val cur = d.mode
            for (m in d.supportedModes) {
                if (m.physicalWidth == cur.physicalWidth && m.physicalHeight == cur.physicalHeight) {
                    rates.add(m.refreshRate)
                    if (Build.VERSION.SDK_INT >= 31) {
                        for (alt in m.alternativeRefreshRates) rates.add(alt)
                    }
                }
            }
            @Suppress("DEPRECATION")
            try {
                for (r in d.supportedRefreshRates) rates.add(r)
            } catch (_: Throwable) {}
            try {
                val infoCls = Class.forName("android.view.DisplayInfo")
                val info = infoCls.getDeclaredConstructor().newInstance()
                val getInfo = d.javaClass.getMethod("getDisplayInfo", infoCls)
                if (getInfo.invoke(d, info) == true) {
                    val f = infoCls.getDeclaredField("supportedRefreshRates")
                    f.isAccessible = true
                    val arr = f.get(info) as? FloatArray
                    if (arr != null) for (r in arr) rates.add(r)
                }
            } catch (_: Throwable) {}
        } catch (_: Throwable) {}
        return rates.filter { it >= 23.5f }.sorted()
    }

    private fun applyVideoSurfaceFrameRate(fps: Float) {
        val surf = videoSurfaceView.holder.surface
        if (surf == null || !surf.isValid) return
        val targetHz = if (fps > 1f) {
            val dbg = debugSysProp("debug.holo.video_hz")
            val dbgVal = dbg.toFloatOrNull()
            if (dbgVal != null && dbgVal >= 0f) {
                dbgVal
            } else {
                val supported = collectSupportedRefreshRates()
                val mapped = DisplayModes.videoRefreshRate(fps, supported)
                if (kotlin.math.abs(lastAppliedVideoHz - mapped) > 0.05f) {
                    Log.i("HoloDisplay", "video fps=$fps supported=$supported -> vote=${mapped}Hz")
                }
                mapped
            }
        } else {
            0f
        }
        lastAppliedVideoHz = targetHz
        try {
            if (Build.VERSION.SDK_INT >= 31) {
                val compat = if (targetHz > 1f) Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE else Surface.FRAME_RATE_COMPATIBILITY_DEFAULT
                val seamless = if (debugSysProp("debug.holo.video_seamless") == "0") {
                    Surface.CHANGE_FRAME_RATE_ALWAYS
                } else {
                    Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS
                }
                surf.setFrameRate(if (targetHz > 1f) targetHz else 0f, compat, seamless)
            } else if (Build.VERSION.SDK_INT >= 30) {
                val compat = if (targetHz > 1f) Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE else Surface.FRAME_RATE_COMPATIBILITY_DEFAULT
                surf.setFrameRate(if (targetHz > 1f) targetHz else 0f, compat)
            }
        } catch (_: Throwable) {}
    }

    /**
     * Hides or restores the full-screen RGBA8888 UI `SurfaceControl` in `SurfaceFlinger` during
     * stationary direct hardware video playback (API 29+) without destroying the `SurfaceView` or
     * its Vulkan swapchain, allowing true single-plane NV12 UBWC DPU scanout (0 RGBA DRAM reads).
     */
    fun onSetUiLayerVisible(visible: Boolean) {
        if (!::uiSurfaceView.isInitialized) return
        synchronized(uiLayerLock) {
            if (uiLayerVisible == visible) return
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                try {
                    val sc = uiSurfaceView.surfaceControl
                    if (sc != null && sc.isValid) {
                        android.view.SurfaceControl.Transaction()
                            .setVisibility(sc, visible)
                            .apply()
                        uiLayerVisible = visible
                    }
                } catch (_: Throwable) {}
            } else {
                // API 26-28: move UI SurfaceView off-screen so Display 0 HWC drops the 2nd full-screen
                // RGBA layer at 120 Hz without destroying the EGL/GLES3 surface.
                uiLayerVisible = visible
                main.post {
                    if (::uiSurfaceView.isInitialized) {
                        uiSurfaceView.translationX = if (uiLayerVisible) 0f else 10000f
                    }
                }
            }
        }
    }

    private fun refreshVideoDecoderSurface(forceNotify: Boolean = false) {
        if (!::videoSurfaceView.isInitialized) return
        val raw = videoSurfaceView.holder.surface?.takeIf { it.isValid }
        if (raw == null) {
            glVideoUpscaler?.release()
            glVideoUpscaler = null
            if (activeDecoderSurface != null) {
                activeDecoderSurface = null
                if (directPlayer.isActive()) directPlayer.detachSurface()
                nativeVideoSurfaceDestroyed()
            }
            return
        }
        val mode = GlVideoUpscalerRules.normalizeMode(videoUpscalerMode)
        val target: Surface = if (mode.isNotEmpty()) {
            val cur = glVideoUpscaler
            val up = if (cur != null && cur.outputSurface === raw) {
                cur.setMode(mode)
                cur.setOutputSize(rawVideoSurfW, rawVideoSurfH)
                cur.setSourceSize(videoOverlayW, videoOverlayH)
                cur
            } else {
                cur?.release()
                try {
                    GlVideoUpscaler(raw, rawVideoSurfW, rawVideoSurfH, videoOverlayW, videoOverlayH, mode)
                } catch (t: Throwable) {
                    Log.w("GlVideoUpscaler", "init failed, falling back to raw Surface: ${t.message}")
                    null
                }
            }
            glVideoUpscaler = up
            up?.decoderSurface ?: raw
        } else {
            glVideoUpscaler?.release()
            glVideoUpscaler = null
            raw
        }
        if (target !== activeDecoderSurface || forceNotify) {
            activeDecoderSurface = target
            nativeVideoSurfaceReady(target)
            if (directPlayer.isActive()) {
                directPlayer.attachSurface(target)
            }
        }
    }

    /** Configures zero-copy GLES3 video upscaling (`gsr`, `fsr`, or `off`) on `videoSurfaceView`. */
    fun onSetVideoUpscaler(mode: String) {
        val norm = GlVideoUpscalerRules.normalizeMode(mode)
        if (videoUpscalerMode == norm && (norm.isEmpty() == (glVideoUpscaler == null))) return
        videoUpscalerMode = norm
        if (Looper.myLooper() == Looper.getMainLooper()) {
            refreshVideoDecoderSurface()
            return
        }
        val waitForSwap = ::videoSurfaceView.isInitialized && videoSurfaceView.holder.surface?.isValid == true
        if (waitForSwap) {
            val latch = java.util.concurrent.CountDownLatch(1)
            main.post {
                try {
                    refreshVideoDecoderSurface()
                } finally {
                    latch.countDown()
                }
            }
            try {
                latch.await(250L, java.util.concurrent.TimeUnit.MILLISECONDS)
            } catch (_: InterruptedException) {}
        } else {
            main.post { refreshVideoDecoderSurface() }
        }
    }

    /** Shows/sizes/hides the hardware DPU `videoSurfaceView` behind the transparent UI surface. */
    fun onSetVideoOverlay(visible: Boolean, videoW: Int, videoH: Int, fps: Float) {
        if (!visible) {
            onSetUiLayerVisible(true)
        }
        main.post {
            videoOverlayVisible = visible
            videoOverlayW = videoW
            videoOverlayH = videoH
            videoOverlayFps = fps
            if (visible) {
                applyVideoOverlayLayout()
                if (videoW > 0 && videoH > 0) {
                    glVideoUpscaler?.setSourceSize(videoW, videoH)
                }
                if (videoSurfaceView.visibility != View.VISIBLE) {
                    videoSurfaceView.visibility = View.VISIBLE
                }
                applyVideoSurfaceFrameRate(fps)
            } else {
                applyVideoSurfaceFrameRate(0f)
                if (videoSurfaceView.visibility != View.GONE) {
                    videoSurfaceView.visibility = View.GONE
                }
            }
        }
    }

    @Volatile private var readerKeepsScreenOn = false
    @Volatile private var playerKeepsScreenOn = false

    private external fun nativeHoloPlay(url: String, resumeMs: Long, audioJson: String, startPaused: Boolean, speed: Float)
    private external fun nativeHoloFocus(paused: Int, volume: Float)
    private external fun nativeDirectActive(active: Boolean)
    private external fun nativeDirectOverlay(active: Boolean, w: Int, h: Int, fps: Float)
    private external fun nativeDirectSubOverlay(w: Int, h: Int, rgba: ByteArray?, nx: Float, ny: Float, nw: Float, nh: Float)
    private external fun nativeDirectState(playing: Boolean, buffering: Boolean, posMs: Long, durMs: Long, w: Int, h: Int)
    private external fun nativeDirectTracks(json: String)
    private external fun nativeDirectEnded()
    private external fun nativeVideosLoaded(json: String, error: String)
    private external fun nativeVideoResolved(token: String, json: String, error: String)
    private external fun nativeTorrentStats(hash: String, json: String)
    private external fun nativePlaybackError(msg: String)
    private external fun nativeHosterLoaded(token: String, json: String, error: String)
    private external fun nativeSubtitleLoaded(url: String, text: String, error: String)
    private external fun nativePipMode(on: Boolean)
    private external fun nativePipAction(action: Int)
    private external fun nativeClosePlayer()
    private external fun nativeWebViewClosed()
    private external fun nativeWebViewCookies(url: String, finalUrl: String, cookies: String, userAgent: String)
    private external fun nativePageSaved(place: String, error: String)
    private external fun nativeClipSaved(place: String, error: String)
    private external fun nativeOpenTranslations()
    private external fun nativePlayerLevels(volume: Float, brightness: Float)

    fun onOpenSourceSettings(sourceId: Long) {
        if (TorrentioRoute.ownsSource(sourceId)) return
        main.post { extHost.openSourceSettings(this, sourceId) }
    }

    /** Clean OkHttp client shared with Rust QuickJS extensions (HTTP/2, Conscrypt TLS, Secure DNS, Brotli). */
    private val jsHttpClient: okhttp3.OkHttpClient by lazy { extHost.jsHttpClient() }

    /**
     * Executes one HTTP request on behalf of the in-process JS extension host over Android's OkHttp
     * HTTP/2 stack. Binary frame format:
     *   [0] == 0: error -> UTF-8 error message bytes
     *   [0] == 1: ok    -> u16 BE status, u32 BE headers_len, UTF-8 "Key\nValue\n" headers, body bytes
     */
    fun onJsHttpSend(method: String, url: String, headersText: String, body: ByteArray): ByteArray {
        val maxBody = 32 * 1024 * 1024
        return try {
            val reqBuilder = okhttp3.Request.Builder().url(url)
            var contentType: okhttp3.MediaType? = null
            var hasRange = false
            if (headersText.isNotEmpty()) {
                val lines = headersText.split('\n')
                var i = 0
                while (i + 1 < lines.size) {
                    val k = lines[i]
                    val v = lines[i + 1]
                    i += 2
                    if (k.isNotEmpty()) {
                        if (k.equals("Content-Type", ignoreCase = true)) {
                            contentType = v.toMediaTypeOrNull()
                        }
                        if (k.equals("Range", ignoreCase = true)) {
                            hasRange = true
                        }
                        if (!k.equals("Accept-Encoding", ignoreCase = true) && !k.equals("Content-Length", ignoreCase = true)) {
                            reqBuilder.addHeader(k, v)
                        }
                    }
                }
            }
            if (hasRange) {
                reqBuilder.header("Accept-Encoding", "identity")
            }
            val upper = method.uppercase(Locale.ROOT)
            val reqBody = if (okhttp3.internal.http.HttpMethod.permitsRequestBody(upper)) {
                body.toRequestBody(contentType)
            } else {
                null
            }
            reqBuilder.method(upper, reqBody)
            jsHttpClient.newCall(reqBuilder.build()).execute().use { resp ->
                val hdrSb = StringBuilder()
                val hs = resp.headers
                for (idx in 0 until hs.size) {
                    val k = hs.name(idx).replace('\n', ' ').replace('\r', ' ')
                    val v = hs.value(idx).replace('\n', ' ').replace('\r', ' ')
                    hdrSb.append(k).append('\n').append(v).append('\n')
                }
                val hdrBytes = hdrSb.toString().toByteArray(Charsets.UTF_8)
                val estBody = resp.body.contentLength().let { if (it in 1L..maxBody.toLong()) it.toInt() else 16384 }
                val out = java.io.ByteArrayOutputStream(1 + 2 + 4 + hdrBytes.size + estBody)
                out.write(1)
                val code = resp.code.coerceIn(0, 65535)
                out.write((code ushr 8) and 0xFF)
                out.write(code and 0xFF)
                val hl = hdrBytes.size
                out.write((hl ushr 24) and 0xFF)
                out.write((hl ushr 16) and 0xFF)
                out.write((hl ushr 8) and 0xFF)
                out.write(hl and 0xFF)
                out.write(hdrBytes)
                if (upper != "HEAD") {
                    val ins = resp.body.byteStream()
                    val chunk = ByteArray(16384)
                    var total = 0
                    while (true) {
                        val n = ins.read(chunk)
                        if (n <= 0) break
                        val take = minOf(n, maxBody - total)
                        if (take > 0) {
                            out.write(chunk, 0, take)
                            total += take
                        }
                        if (total >= maxBody) break
                    }
                }
                out.toByteArray()
            }
        } catch (e: Throwable) {
            val msg = (e.message ?: e.javaClass.simpleName).toByteArray(Charsets.UTF_8)
            val out = ByteArray(1 + msg.size)
            out[0] = 0
            System.arraycopy(msg, 0, out, 1, msg.size)
            out
        }
    }

    /** A title's page: the extension says where it is (getMangaUrl); [fallback] when it cannot. */
    fun onOpenTitleWebsite(sourceId: Long, url: String, title: String, fallback: String) {
        // Dedicated thread so Open in browser never queues behind ioPool during large update checks.
        Thread({
            val page = runCatching {
                ExtensionCalls.titleWebUrl(extHost.sourceObject(sourceId), url, title, fallback)
            }.getOrDefault(fallback)
            onOpenWebView(page.ifBlank { fallback }, title)
        }, "open-title-web").apply { isDaemon = true }.start()
    }

    fun onOpenWebView(url: String, title: String) {
        main.post {
            val d = resources.displayMetrics.density
            val dlg = Dialog(this, android.R.style.Theme_DeviceDefault_NoActionBar_Fullscreen)
            val box = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setBackgroundColor(Color.parseColor("#0C0C0C"))
            }
            val bar = LinearLayout(this).apply {
                orientation = LinearLayout.HORIZONTAL
                setBackgroundColor(Color.parseColor("#141414"))
                setPadding((14 * d).toInt(), (12 * d).toInt(), (14 * d).toInt(), (12 * d).toInt())
                gravity = Gravity.CENTER_VERTICAL
            }
            val tv = TextView(this).apply {
                text = title.ifEmpty { "WebView" }
                setTextColor(Color.parseColor("#33B5E5"))
                textSize = 16f
                typeface = Typeface.DEFAULT_BOLD
                maxLines = 1
                ellipsize = android.text.TextUtils.TruncateAt.END
            }
            val extBtn = TextView(this).apply {
                text = uiText("Browser").uppercase(Locale.ROOT)
                setTextColor(Color.parseColor("#33B5E5"))
                textSize = 13f
                typeface = Typeface.DEFAULT_BOLD
                setPadding((10 * d).toInt(), (6 * d).toInt(), (10 * d).toInt(), (6 * d).toInt())
            }
            val done = TextView(this).apply {
                text = uiText("Done").uppercase(Locale.ROOT)
                setTextColor(Color.parseColor("#F5F5F5"))
                textSize = 14f
                typeface = Typeface.DEFAULT_BOLD
                setPadding((10 * d).toInt(), (6 * d).toInt(), (6 * d).toInt(), (6 * d).toInt())
            }
            bar.addView(tv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            bar.addView(extBtn)
            bar.addView(done)
            if (eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor.hasFailedCheck(url)) {
                extHost.clearCloudflareClearance(url)
            }
            val prog = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
                max = 100
                progress = 10
                isIndeterminate = false
                progressDrawable?.setColorFilter(Color.parseColor("#33B5E5"), android.graphics.PorterDuff.Mode.SRC_IN)
                visibility = View.VISIBLE
            }
            val div = View(this).apply { setBackgroundColor(Color.parseColor("#2A2A2A")) }
            var destroyed = false
            var lastUrl = url
            var webUa = ""
            val wv = WebView(this).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.databaseEnabled = true
                settings.useWideViewPort = true
                settings.loadWithOverviewMode = true
                settings.setSupportZoom(true)
                settings.builtInZoomControls = true
                settings.displayZoomControls = false
                settings.setSupportMultipleWindows(true)
                webUa = settings.userAgentString.orEmpty()
                webChromeClient = object : WebChromeClient() {
                    override fun onProgressChanged(view: WebView?, newProgress: Int) {
                        prog.progress = newProgress.coerceIn(5, 100)
                        prog.visibility = if (newProgress >= 100) View.GONE else View.VISIBLE
                    }

                    override fun onCreateWindow(
                        view: WebView?,
                        isDialog: Boolean,
                        isUserGesture: Boolean,
                        resultMsg: Message?,
                    ): Boolean {
                        val hit = view?.hitTestResult?.extra
                        if (!hit.isNullOrBlank() && (hit.startsWith("http://") || hit.startsWith("https://"))) {
                            view.loadUrl(hit)
                            return false
                        }
                        val temp = WebView(this@MainActivity)
                        temp.webViewClient = object : WebViewClient() {
                            override fun shouldOverrideUrlLoading(v: WebView?, u: String?): Boolean {
                                if (!u.isNullOrBlank()) view?.loadUrl(u)
                                temp.destroy()
                                return true
                            }
                        }
                        (resultMsg?.obj as? WebView.WebViewTransport)?.webView = temp
                        resultMsg?.sendToTarget()
                        return true
                    }
                }
                CookieManager.getInstance().setAcceptCookie(true)
                CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
                webViewClient = object : WebViewClient() {
                    override fun onPageFinished(view: WebView?, pageUrl: String?) {
                        if (!pageUrl.isNullOrBlank()) lastUrl = pageUrl
                        prog.visibility = View.GONE
                    }
                }
                loadUrl(url)
            }
            extBtn.setOnClickListener {
                val target = runCatching { wv.url }.getOrNull()?.takeIf { it.isNotBlank() } ?: lastUrl.ifEmpty { url }
                runCatching {
                    startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(target)))
                }.onFailure {
                    nativeToast(uiText("No browser app available"))
                }
            }
            done.setOnClickListener {
                CookieManager.getInstance().flush()
                runCatching { wv.url }?.getOrNull()?.takeIf { it.isNotBlank() }?.let { lastUrl = it }
                if (!destroyed) {
                    destroyed = true
                    wv.destroy()
                }
                dlg.dismiss()
            }
            box.addView(bar)
            box.addView(prog, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (3 * d).toInt().coerceAtLeast(2)))
            box.addView(div, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (1 * d).toInt().coerceAtLeast(1)))
            box.addView(wv, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
            dlg.setContentView(box)
            dlg.setOnDismissListener {
                CookieManager.getInstance().flush()
                if (!destroyed) {
                    runCatching { wv.url }?.getOrNull()?.takeIf { it.isNotBlank() }?.let { lastUrl = it }
                }
                val finalUrl = lastUrl.ifEmpty { url }
                val rawCookies = runCatching {
                    val cm = CookieManager.getInstance()
                    val a = cm.getCookie(finalUrl).orEmpty()
                    val b = if (finalUrl != url) cm.getCookie(url).orEmpty() else ""
                    listOf(a, b).filter { it.isNotBlank() }.distinct().joinToString("; ")
                }.getOrDefault("")
                eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor.clearFailedCheck(url)
                if (!destroyed) {
                    destroyed = true
                    wv.destroy()
                }
                if (rawCookies.isNotBlank() || webUa.isNotBlank()) {
                    nativeWebViewCookies(url, finalUrl, rawCookies, webUa)
                }
                // Whatever failed behind it (often a site check) gets loaded again.
                nativeWebViewClosed()
            }
            dlg.show()
        }
    }

    fun onCancelGlobalSearch() {
        globalSearchEpoch += 1
    }

    fun onCancelMigrateSearch() {
        migrateSearchEpoch += 1
    }

    fun onCancelReaderPages() {
        val next = readerPageEpoch + 1
        readerPageEpoch = next
        pagePool.queue.removeIf { task ->
            task is ExtensionCalls.PrioritizedTask && task.priority > 0 && task.epoch < next
        }
    }

    fun onFetchGlobalSearch(sourceId: Long, query: String) {
        latestGlobalSearch = query
        val epoch = globalSearchEpoch
        globalSearchPool.execute {
            if (epoch != globalSearchEpoch || query != latestGlobalSearch) return@execute
            searchOneSource(sourceId, query) { epoch == globalSearchEpoch && query == latestGlobalSearch }
        }
    }

    /** A bulk migration's search (bounded parallel batch); a typed search never drops it,
     *  but leaving or restarting bulk migration cancels all queued jobs immediately. */
    fun onFetchMigrateMatch(sourceId: Long, query: String) {
        latestMigrateMatch = query
        val epoch = migrateSearchEpoch
        globalSearchPool.execute {
            if (epoch != migrateSearchEpoch) return@execute
            searchOneSource(sourceId, query) { epoch == migrateSearchEpoch }
        }
    }

    private fun searchOneSource(sourceId: Long, query: String, stillValid: () -> Boolean) {
        run {
            val job = globalSearchWorkers.submit<Triple<String, Boolean, String>> {
                extHost.fetchSourceFeed(sourceId, 2, query, 1)
            }
            val (json, err) = try {
                val (j, _, e) = job.get(GLOBAL_SEARCH_LIMIT_S, java.util.concurrent.TimeUnit.SECONDS)
                j to e
            } catch (_: java.util.concurrent.TimeoutException) {
                job.cancel(true)
                "[]" to uiText("Timed out after {seconds} s").replace("{seconds}", GLOBAL_SEARCH_LIMIT_S.toString())
            } catch (t: Throwable) {
                "[]" to (t.cause?.message ?: t.message ?: uiText("Search failed"))
            }
            if (!stillValid()) return
            nativeGlobalSearchLoaded(sourceId, query, json, err)
        }
    }

    fun onCopyToClipboard(label: String, text: String) {
        main.post {
            if (biometricPromptActive) return@post
            try {
                val cm = getSystemService(CLIPBOARD_SERVICE) as? ClipboardManager
                cm?.setPrimaryClip(ClipData.newPlainText(label, text))
            } catch (_: Throwable) {
            }
        }
    }

    fun onShowSelectableText(title: String, body: String) {
        main.post {
            val d = resources.displayMetrics.density
            val dlg = Dialog(this)
            dlg.requestWindowFeature(Window.FEATURE_NO_TITLE)
            dlg.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))

            val box = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = GradientDrawable().apply {
                    setColor(Color.parseColor("#141414"))
                    cornerRadius = 0f
                    setStroke((1.5f * d).toInt().coerceAtLeast(1), Color.parseColor("#33B5E5"))
                }
                minimumWidth = (330 * d).toInt()
            }
            val tvTitle = TextView(this).apply {
                text = title
                setTextColor(Color.parseColor("#33B5E5"))
                textSize = 17f
                typeface = Typeface.DEFAULT_BOLD
                setPadding((18 * d).toInt(), (14 * d).toInt(), (18 * d).toInt(), (10 * d).toInt())
            }
            box.addView(tvTitle)
            box.addView(
                View(this).apply { setBackgroundColor(Color.parseColor("#33B5E5")) },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (2 * d).toInt())
            )
            val scroll = android.widget.ScrollView(this).apply {
                isVerticalScrollBarEnabled = true
            }
            val tvBody = TextView(this).apply {
                text = body
                setTextColor(Color.parseColor("#F5F5F5"))
                setHighlightColor(Color.parseColor("#6633B5E5"))
                textSize = 14.5f
                setLineSpacing(3 * d, 1.0f)
                setTextIsSelectable(true)
                setPadding((18 * d).toInt(), (14 * d).toInt(), (18 * d).toInt(), (14 * d).toInt())
            }
            scroll.addView(tvBody)
            box.addView(
                scroll,
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (340 * d).toInt())
            )
            box.addView(
                View(this).apply { setBackgroundColor(Color.parseColor("#2A2A2A")) },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, d.toInt().coerceAtLeast(1))
            )
            val btns = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            val bCopy = TextView(this).apply {
                text = uiText("COPY ALL")
                gravity = Gravity.CENTER
                setTextColor(Color.parseColor("#33B5E5"))
                textSize = 13.5f
                typeface = Typeface.DEFAULT_BOLD
                setOnClickListener {
                    onCopyToClipboard("manga info", body)
                    nativeToast(uiText("Copied all text"))
                    dlg.dismiss()
                }
            }
            val bClose = TextView(this).apply {
                text = uiText("CLOSE")
                gravity = Gravity.CENTER
                setTextColor(Color.parseColor("#CCCCCC"))
                textSize = 13.5f
                typeface = Typeface.DEFAULT_BOLD
                setOnClickListener { dlg.dismiss() }
            }
            btns.addView(bCopy, LinearLayout.LayoutParams(0, (46 * d).toInt(), 1f))
            btns.addView(
                View(this).apply { setBackgroundColor(Color.parseColor("#2A2A2A")) },
                LinearLayout.LayoutParams(d.toInt().coerceAtLeast(1), (46 * d).toInt())
            )
            btns.addView(bClose, LinearLayout.LayoutParams(0, (46 * d).toInt(), 1f))
            box.addView(btns)
            dlg.setContentView(box)
            dlg.show()
        }
    }

    /**
     * The app's question box moved, opened or closed: lay the typing line over its field
     * (pixels). [cls] is the keyboard: 0 text, 1 web address, 2 text without suggestions,
     * 3 hidden (no suggestions, no autocorrect, nothing kept for the keyboard's learning).
     * [reset] empties the line to [initial] (a new question or step); otherwise the letters
     * are left alone. [focus] raises the keyboard into it.
     */
    fun onShowPromptInput(
        show: Boolean,
        focus: Boolean,
        reset: Boolean,
        cls: Int,
        initial: String,
        hint: String,
        x: Int,
        y: Int,
        w: Int,
        h: Int,
        textInk: Int,
        hintInk: Int,
    ) {
        main.post {
            val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager
            if (!show) {
                promptVisible = false
                imm?.hideSoftInputFromWindow(promptInput.windowToken, 0)
                promptInput.clearFocus()
                suppressPromptCallback = true
                promptInput.setText("")
                suppressPromptCallback = false
                promptInput.visibility = View.GONE
                return@post
            }
            val lp = promptInput.layoutParams as FrameLayout.LayoutParams
            lp.width = w
            lp.height = h
            lp.leftMargin = x
            lp.topMargin = y
            promptInput.layoutParams = lp
            val t = 0xFF000000.toInt() or textInk
            promptInput.setTextColor(t)
            promptInput.setHintTextColor(0xFF000000.toInt() or hintInk)
            promptInput.highlightColor = 0x55000000 or (textInk and 0xFFFFFF)
            if (Build.VERSION.SDK_INT >= 29) {
                promptInput.textCursorDrawable?.setTint(t)
            }
            if (reset || !promptVisible) {
                promptInput.hint = hint
                // The type is set before the letters: changing it keeps what is typed, so it is
                // emptied first and the question's own start put in.
                val kind = when (cls) {
                    1 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                    2 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                    3 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                    4 -> InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL
                    5 -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                    else -> InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                }
                promptInput.inputType = kind
                // Hidden answers are not for the keyboard to learn from.
                promptInput.imeOptions = EditorInfo.IME_ACTION_DONE or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
                    (if (cls == 3) EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING else 0)
                // setInputType on a single line resets the transformation method: set it again.
                promptInput.setSingleLine(true)
                promptInput.transformationMethod = if (cls == 3) {
                    android.text.method.PasswordTransformationMethod.getInstance()
                } else {
                    null
                }
                suppressPromptCallback = true
                promptInput.setText(initial)
                promptInput.setSelection(initial.length)
                suppressPromptCallback = false
                imm?.restartInput(promptInput)
            }
            promptVisible = true
            promptInput.visibility = View.VISIBLE
            if (focus) {
                promptInput.requestFocus()
                imm?.showSoftInput(promptInput, InputMethodManager.SHOW_IMPLICIT)
            }
        }
    }

    fun onShowInlineSearch(
        show: Boolean,
        focus: Boolean,
        initial: String,
        hint: String,
        topPx: Int,
        heightPx: Int,
        leftPx: Int,
        rightPx: Int,
    ) {
        main.post {
            val imm = getSystemService(INPUT_METHOD_SERVICE) as? InputMethodManager
            if (show) {
                val lp = inlineSearch.layoutParams as FrameLayout.LayoutParams
                lp.topMargin = topPx
                lp.height = heightPx
                lp.leftMargin = leftPx
                lp.rightMargin = rightPx
                inlineSearch.layoutParams = lp
                inlineSearch.hint = hint
                suppressSearchCallback = true
                if (inlineSearch.text.toString() != initial) {
                    inlineSearch.setText(initial)
                    inlineSearch.setSelection(initial.length)
                }
                suppressSearchCallback = false
                inlineSearch.visibility = View.VISIBLE
                if (focus) {
                    inlineSearch.requestFocus()
                    imm?.showSoftInput(inlineSearch, InputMethodManager.SHOW_IMPLICIT)
                } else {
                    // The box stays to show the search; only the keyboard goes.
                    imm?.hideSoftInputFromWindow(inlineSearch.windowToken, 0)
                    inlineSearch.clearFocus()
                }
            } else {
                imm?.hideSoftInputFromWindow(inlineSearch.windowToken, 0)
                inlineSearch.clearFocus()
                inlineSearch.visibility = View.GONE
            }
        }
    }

    @Suppress("unused")
    fun safScanManga(treeUri: String, query: String): String =
        LocalSafSource.scanMangaJson(this, treeUri, query)

    @Suppress("unused")
    fun safScanChapters(mangaUri: String): String =
        LocalSafSource.scanChaptersJson(this, mangaUri)

    @Suppress("unused")
    fun safListPages(chapterUri: String): String =
        LocalSafSource.listPagesJson(this, chapterUri)

    @Suppress("unused")
    fun safReadImage(uri: String): ByteArray? =
        LocalSafSource.readImageBytes(this, uri)

    fun onPickLocalFolder() {
        main.post {
            if (biometricPromptActive) return@post
            try {
                pickingDocument = true
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_PICK_FOLDER)
            } catch (_: Throwable) {
                pickingDocument = false
                nativeToast(uiText("Cannot open folder picker"))
            }
        }
    }

    @Suppress("unused")
    fun onScanQrCode() {
        main.post {
            if (biometricPromptActive) return@post
            try {
                @Suppress("DEPRECATION")
                startActivityForResult(Intent(this, QrScannerActivity::class.java), REQ_SCAN_QR)
            } catch (_: Throwable) {
                nativeOpenLanCodePrompt()
            }
        }
    }

    private fun ensureBleManager(): BleNearbyManager {
        bleManager?.let { return it }
        val mgr = BleNearbyManager(
            context = applicationContext,
            onPeerFound = { id, name, rssi -> nativeBlePeerFound(id, name, rssi) },
            onConnected = { mtu -> nativeBleConnected(mtu) },
            onMtuChanged = { mtu -> nativeBleMtuChanged(mtu) },
            onRx = { data -> nativeBleRx(data) },
            onError = { msg -> nativeBleError(msg) },
            onDisconnected = { nativeBleDisconnected() },
        )
        bleManager = mgr
        return mgr
    }

    private fun withBlePermissions(action: () -> Unit) {
        val needed = if (Build.VERSION.SDK_INT >= 31) {
            arrayOf(
                android.Manifest.permission.BLUETOOTH_SCAN,
                android.Manifest.permission.BLUETOOTH_ADVERTISE,
                android.Manifest.permission.BLUETOOTH_CONNECT,
            )
        } else {
            arrayOf(android.Manifest.permission.ACCESS_FINE_LOCATION)
        }
        val missing = needed.filter { checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (missing.isEmpty()) {
            action()
        } else {
            pendingBleAction = action
            requestPermissions(missing.toTypedArray(), REQ_BLE_PERMS)
        }
    }

    @Suppress("unused")
    fun onBleStartReceive(deviceName: String) {
        main.post {
            withBlePermissions {
                ensureBleManager().startReceive(deviceName)
            }
        }
    }

    @Suppress("unused")
    fun onBleStartScan() {
        main.post {
            withBlePermissions {
                ensureBleManager().startScan()
            }
        }
    }

    @Suppress("unused")
    fun onBleConnectPeer(peerId: String) {
        main.post {
            ensureBleManager().connectPeer(peerId)
        }
    }

    @Suppress("unused")
    fun onBleSendPackets(packed: ByteArray) {
        val pkts = ArrayList<ByteArray>()
        var off = 0
        while (off + 2 <= packed.size) {
            val len = ((packed[off].toInt() and 0xFF) shl 8) or (packed[off + 1].toInt() and 0xFF)
            off += 2
            if (len <= 0 || off + len > packed.size) break
            pkts.add(packed.copyOfRange(off, off + len))
            off += len
        }
        if (pkts.isNotEmpty()) {
            bleManager?.sendPackets(pkts)
        }
    }

    @Suppress("unused")
    fun onBleStop() {
        main.post {
            pendingBleAction = null
            bleManager?.stop()
        }
    }

    fun onPickBackupToRestore(presetPrivate: Boolean) {
        presetRestorePrivate = presetPrivate
        main.post {
            if (biometricPromptActive) return@post
            try {
                pickingDocument = true
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                }
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_RESTORE_BACKUP)
            } catch (_: Throwable) {
                pickingDocument = false
                nativeToast(uiText("Cannot open file picker"))
            }
        }
    }

    fun onPickBackupToCreate(isPrivate: Boolean) {
        pendingBackupPrivate = isPrivate
        main.post {
            if (biometricPromptActive) return@post
            try {
                pickingDocument = true
                val stamp = SimpleDateFormat("yyyy-MM-dd_HH-mm", Locale.US).format(Date())
                val prefix = if (isPrivate) "holo_manga_private_" else "holo_manga_"
                val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "application/octet-stream"
                    putExtra(Intent.EXTRA_TITLE, "$prefix$stamp.tachibk")
                }
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_CREATE_BACKUP)
            } catch (_: Throwable) {
                pickingDocument = false
                nativeToast(uiText("Cannot open backup save picker"))
            }
        }
    }

    fun onBackupCreated(tempPath: String) {
        val uri = pendingBackupSaveUri ?: return
        pendingBackupSaveUri = null
        ioPool.execute {
            try {
                val src = File(tempPath)
                contentResolver.openOutputStream(uri)?.use { out ->
                    src.inputStream().use { inp -> inp.copyTo(out) }
                }
                src.delete()
            } catch (t: Throwable) {
                nativeToast(uiText("Failed saving backup: {error}").replace("{error}", t.message.orEmpty()))
            }
        }
    }

    fun onClearCoverCache() {
        ioPool.execute { extHost.clearCoverCache() }
    }

    fun onUpdateCachePolicy(poolMb: Int, ttlDays: Int) {
        DiskImageCache.setCachePolicy(poolMb, ttlDays)
        ioPool.execute { extHost.trimCachePool() }
    }

    private val downloadCancels = DownloadCancels()

    fun onCancelDownload(chapterId: Long) {
        downloadCancels.cancel(chapterId)
    }

    fun onDownloadChapter(sourceId: Long, mangaId: Long, chapterId: Long, chapterUrl: String, chapterName: String) {
        val ticket = downloadCancels.ticket(chapterId)
        downloadPool.execute {
            val cancelled = { downloadCancels.isCancelled(chapterId, ticket) }
            if (cancelled()) {
                nativeChapterDownloadDone(chapterId, "", "Cancelled")
                return@execute
            }
            val (localDir, err) = extHost.downloadChapter(sourceId, mangaId, chapterId, chapterUrl, cancelled) { done, total ->
                nativeChapterDownloadProgress(chapterId, done, total)
            }
            nativeChapterDownloadDone(chapterId, localDir, err)
        }
    }

    /** Episodes download one at a time: they are large, and sites limit how fast one client pulls. */
    private val episodePool = Executors.newSingleThreadExecutor(bgThreadFactory("epdl", android.os.Process.THREAD_PRIORITY_LOWEST))
    private val episodeDownloader by lazy {
        EpisodeDownloader(
            extHost.httpClient().newBuilder().cache(null).readTimeout(60, java.util.concurrent.TimeUnit.SECONDS).build(),
            fetchVideos = { s, u -> extHost.fetchVideos(s, u, "d") },
            loadHoster = { t -> extHost.loadHoster(t) },
            resolveVideo = { t -> extHost.resolveVideo(t) },
        )
    }

    fun onDownloadEpisode(sourceId: Long, mangaId: Long, chapterId: Long, episodeUrl: String, episodeName: String, quality: String) {
        if (TorrentioRoute.ownsSource(sourceId)) {
            nativeChapterDownloadDone(chapterId, "", "Torrentio episodes can't be saved to the phone.")
            return
        }
        val ticket = downloadCancels.ticket(chapterId)
        episodePool.execute {
            val cancelled = { downloadCancels.isCancelled(chapterId, ticket) }
            if (cancelled()) {
                nativeChapterDownloadDone(chapterId, "", "Cancelled")
                return@execute
            }
            val (dir, err) = episodeDownloader.download(
                sourceId, mangaId, chapterId, episodeUrl, quality, extHost.downloadsRoot(), cancelled,
            ) { doneKb, totalKb -> nativeChapterDownloadProgress(chapterId, doneKb, totalKb) }
            nativeChapterDownloadDone(chapterId, dir, err)
        }
    }

    fun onClearAllDownloads() {
        ioPool.execute { extHost.clearAllDownloads() }
    }

    fun onSetKeepScreenOn(on: Boolean) {
        readerKeepsScreenOn = on
        main.post { syncKeepScreenOn() }
    }

    /** A short buzz: a hold picked a chapter. */
    fun onHaptic() {
        main.post { window.decorView.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS) }
    }

    fun onExitApp() {
        main.post { finish() }
    }

    /** Tells the Add-ons page: kind 0 bytes (a of b), 1 failed (text), 2 cancelled, 3 done, 4 deleted, 5 size on disk, 6 found on the phone (quietly), 7 size of the file a download fetches, 8 a page's key, 9 the answer to is-there-a-later-add-on (text is JSON), 10 that check was not made, 11 the add-on was updated. */
    private fun addonNews(kind: Int, addon: String, a: Long = 0, b: Long = 0, text: String = "") =
        nativeAddonNews(kind, addon, a, b, text)

    /** What each add-on takes on this phone, off the main thread. */
    private fun reportAddonDisk() {
        addonPool.execute {
            addonNews(5, "translate", TranslatePack.diskBytes(this))
            addonNews(5, "qualcomm", NpuRuntime.diskBytes(this))
            addonNews(5, "torrentio", TorrentioAddon.diskBytes(this))
            // Already on the phone: its sources join Browse, with no "ready" message.
            if (TorrentioAddon.isIntact(this)) addonNews(6, "torrentio")
        }
    }

    fun onInstallNpuRuntime() {
        npuCancel.set(false)
        addonPool.execute {
            val (ok, msg) = NpuRuntime.installFromMaven(this, npuCancel) { done, total -> addonNews(0, "qualcomm", done, total) }
            when {
                ok -> {
                    nativeNpuUpdated(NpuRuntime.statusSummary(this), NpuRuntime.isInstalled(this))
                    addonNews(3, "qualcomm")
                    reportAddonDisk()
                }
                msg == NpuRuntime.CANCELLED -> addonNews(2, "qualcomm")
                else -> addonNews(1, "qualcomm", text = msg)
            }
        }
    }

    /** [source] and [keys] come from the app's core (its one source line and what it remembers of each page's key). */
    fun onDownloadTorrentio(source: String, keys: String) {
        tioCancel.set(false)
        addonPool.execute {
            val (ok, msg) = TorrentioAddon.download(this, source, keys, tioCancel, { done, total -> addonNews(0, "torrentio", done, total) }) { src, key -> addonNews(8, "torrentio", text = "$src|$key") }
            when {
                ok -> {
                    addonNews(3, "torrentio")
                    reportAddonDisk()
                }
                msg == TorrentioAddon.CANCELLED -> addonNews(2, "torrentio")
                else -> addonNews(1, "torrentio", text = msg)
            }
        }
    }

    /** The Add-ons page asks whether the source has a later add-on: answered with news kind 9 (the line of JSON) or 10 (no check made). */
    fun onCheckTorrentioUpdate(source: String, keys: String, mobileData: Boolean) {
        addonPool.execute {
            val answer = try { TorrentioAddon.checkUpdate(this, source, keys, mobileData) } catch (_: Exception) { "{}" }
            if (answer == null) addonNews(10, "torrentio") else addonNews(9, "torrentio", text = answer)
        }
    }

    /** Update on the Add-ons page: replaces the add-on's program, keeping its data. Kind 11 says it is in place (text "restart" when it ran in this run of the app). */
    fun onUpdateTorrentio(source: String, keys: String) {
        tioCancel.set(false)
        addonPool.execute {
            val (ok, msg) = TorrentioAddon.download(this, source, keys, tioCancel, { done, total -> addonNews(0, "torrentio", done, total) }, update = true) { src, key -> addonNews(8, "torrentio", text = "$src|$key") }
            when {
                ok -> {
                    addonNews(11, "torrentio", text = if (TorrentioAddon.loadedThisRun) "restart" else "")
                    reportAddonDisk()
                }
                msg == TorrentioAddon.CANCELLED -> addonNews(2, "torrentio")
                else -> addonNews(1, "torrentio", text = msg)
            }
        }
    }

    fun onDownloadTranslatePack(langs: String) {
        packCancel.set(false)
        addonPool.execute {
            val want = langs.split(',').map { it.trim() }.filter { it.isNotEmpty() }.toSet()
            val (ok, msg) = TranslatePack.download(this, want, packCancel, { done, total -> addonNews(0, "translate", done, total) }) { }
            nativeTranslatePackChanged()
            when {
                ok -> {
                    addonNews(3, "translate")
                    reportAddonDisk()
                }
                msg == TranslatePack.CANCELLED -> addonNews(2, "translate")
                else -> addonNews(1, "translate", text = msg.removePrefix("Translation pack download failed: "))
            }
        }
    }

    fun onDeleteTranslatePack() {
        addonPool.execute {
            TranslatePack.delete(this)
            nativeTranslatePackChanged()
            addonNews(4, "translate")
        }
    }

    /** Cancel on the Add-ons page: stops the download and removes what it saved. */
    fun onCancelAddon(addon: String) {
        when (addon) {
            "qualcomm" -> npuCancel.set(true)
            "translate" -> packCancel.set(true)
            "torrentio" -> tioCancel.set(true)
        }
    }

    private fun appUserAgent(): String {
        val ver = try {
            packageManager.getPackageInfo(packageName, 0).versionName
        } catch (_: Exception) {
            null
        } ?: "0"
        return "Holo Manga/$ver"
    }

    fun onCheckAppUpdate(url: String, quiet: Boolean) {
        addonPool.execute {
            AppUpdater.cleanupParts(cacheDir)
            val override = if (isDebuggableBuild()) debugUpdateUrl else null
            val targetUrl = override ?: url
            val allowLoopback = override != null
            val client = if (allowLoopback) {
                okhttp3.OkHttpClient.Builder()
                    .connectTimeout(20, java.util.concurrent.TimeUnit.SECONDS)
                    .readTimeout(60, java.util.concurrent.TimeUnit.SECONDS)
                    .build()
            } else {
                AppUpdater.client()
            }
            when (val res = AppUpdater.fetchReleaseJson(client, targetUrl, appUserAgent(), allowLoopback)) {
                is AppUpdater.FetchResult.Body -> nativeAppUpdateNews(0, quiet, 0L, if (allowLoopback) 1L else 0L, res.json)
                AppUpdater.FetchResult.NotFound -> nativeAppUpdateNews(0, quiet, 1L, 0L, "")
                is AppUpdater.FetchResult.Error -> nativeAppUpdateNews(0, quiet, 2L, 0L, res.message)
            }
        }
    }

    fun onDownloadAppUpdate(url: String, assetName: String, size: Long, sha256: String, checksumsUrl: String) {
        appUpdateCancel.set(false)
        pendingInstallApk = null
        addonPool.execute {
            val allowLoopback = isDebuggableBuild() && debugUpdateUrl != null
            val client = if (allowLoopback) {
                okhttp3.OkHttpClient.Builder()
                    .connectTimeout(20, java.util.concurrent.TimeUnit.SECONDS)
                    .readTimeout(60, java.util.concurrent.TimeUnit.SECONDS)
                    .build()
            } else {
                AppUpdater.client()
            }
            val stageDir = java.io.File(cacheDir, "app-update")
            when (val res = AppUpdater.downloadAndVerify(
                client,
                stageDir,
                url,
                assetName,
                size,
                sha256,
                checksumsUrl,
                appUserAgent(),
                appUpdateCancel,
                allowLoopback,
            ) { done, total -> nativeAppUpdateNews(1, false, done, total, "") }) {
                is AppUpdater.DownloadResult.Saved -> {
                    nativeAppUpdateNews(2, false, 0L, 0L, "")
                    when (val installRes = AppUpdater.installApk(this, res.file)) {
                        AppUpdater.InstallResult.SessionCommitted -> {
                            // PackageInstaller session committed; AppUpdateInstallReceiver will
                            // launch the OS confirm sheet (if required) and deliver final status.
                        }
                        AppUpdater.InstallResult.NeedsPermission -> {
                            pendingInstallApk = res.file
                            nativeAppUpdateNews(3, false, 0L, 0L, uiText("Allow installs from Holo Manga to finish updating"))
                        }
                        is AppUpdater.InstallResult.Error ->
                            nativeAppUpdateNews(5, false, 0L, 0L, installRes.message)
                    }
                }
                AppUpdater.DownloadResult.Cancelled -> nativeAppUpdateNews(4, false, 0L, 0L, "")
                is AppUpdater.DownloadResult.Error -> nativeAppUpdateNews(5, false, 0L, 0L, res.message)
            }
        }
    }

    fun onCancelAppUpdate() {
        appUpdateCancel.set(true)
    }

    /** Delete on the Add-ons page (the translation pack has onDeleteTranslatePack). */
    fun onDeleteAddon(addon: String) {
        if (addon == "torrentio") {
            addonPool.execute {
                TorrentioAddon.delete(this)
                addonNews(4, "torrentio")
            }
            return
        }
        if (addon != "qualcomm") return
        addonPool.execute {
            NpuRuntime.delete(this)
            nativeNpuUpdated(NpuRuntime.statusSummary(this), false)
            addonNews(4, "qualcomm")
        }
    }

    // --- Holo Security Private Library: Hardware TEE BiometricPrompt, FLAG_SECURE & Dark Holo Dialogs ---

    fun onSetSecureScreen(secure: Boolean) {
        secureScreenActive = secure
        main.post {
            if (secure) window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }

    fun canUseBiometrics(): Boolean {
        if (Build.VERSION.SDK_INT < 28) return false
        if (Build.VERSION.SDK_INT >= 30) {
            val bm = getSystemService(BiometricManager::class.java)
            return bm != null && bm.canAuthenticate(BiometricManager.Authenticators.BIOMETRIC_STRONG) ==
                BiometricManager.BIOMETRIC_SUCCESS
        }
        @Suppress("DEPRECATION")
        return packageManager.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT)
    }

    fun hasPrivateBiometric(): Boolean =
        canUseBiometrics() && File(filesDir, VAULT_BIO_FILE).isFile

    fun onClearPrivateBiometric() {
        val f = File(filesDir, VAULT_BIO_FILE)
        if (f.exists()) f.delete()
        try {
            val ks = KeyStore.getInstance("AndroidKeyStore")
            ks.load(null)
            if (ks.containsAlias(VAULT_BIO_ALIAS)) ks.deleteEntry(VAULT_BIO_ALIAS)
        } catch (_: Exception) {
        }
    }

    private fun getOrCreateBioKey(recreate: Boolean): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore")
        ks.load(null)
        if (recreate && ks.containsAlias(VAULT_BIO_ALIAS)) {
            ks.deleteEntry(VAULT_BIO_ALIAS)
        }
        if (ks.containsAlias(VAULT_BIO_ALIAS)) {
            return ks.getKey(VAULT_BIO_ALIAS, null) as SecretKey
        }
        val kg = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        val spec = KeyGenParameterSpec.Builder(
            VAULT_BIO_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
            .setInvalidatedByBiometricEnrollment(true)
        if (Build.VERSION.SDK_INT >= 30) {
            spec.setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
        }
        kg.init(spec.build())
        return kg.generateKey()
    }

    fun onEnrollPrivateBiometric(masterKey32: ByteArray?) {
        if (Build.VERSION.SDK_INT < 28 || masterKey32 == null || masterKey32.size != 32 || !canUseBiometrics()) {
            nativePrivateBioResult(0, null, "")
            return
        }
        val keyCopy = masterKey32.copyOf(32)
        main.post {
            if (biometricPromptActive) return@post
            try {
                val sk = getOrCreateBioKey(true)
                val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                cipher.init(Cipher.ENCRYPT_MODE, sk)

                val prompt = BiometricPrompt.Builder(this)
                    .setTitle(uiText("Enable Biometric Unlock"))
                    .setNegativeButton(uiText("Skip"), mainExecutor) { _, _ ->
                        Arrays.fill(keyCopy, 0.toByte())
                        biometricPromptActive = false
                        nativePrivateBioResult(0, null, "")
                    }
                    .build()
                biometricPromptActive = true
                prompt.authenticate(
                    BiometricPrompt.CryptoObject(cipher),
                    CancellationSignal(),
                    mainExecutor,
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(res: BiometricPrompt.AuthenticationResult) {
                            biometricPromptActive = false
                            try {
                                val c = res.cryptoObject?.cipher ?: throw IllegalStateException("Missing cipher")
                                val iv = c.iv
                                val ct = c.doFinal(keyCopy)
                                val tmp = File(filesDir, "$VAULT_BIO_FILE.tmp")
                                val dst = File(filesDir, VAULT_BIO_FILE)
                                tmp.outputStream().use { fos ->
                                    fos.write(iv.size)
                                    fos.write(iv)
                                    fos.write(ct)
                                }
                                tmp.renameTo(dst)
                                nativePrivateBioResult(1, null, "")
                            } catch (_: Exception) {
                                nativePrivateBioResult(0, null, uiText("Biometric setup failed"))
                            } finally {
                                Arrays.fill(keyCopy, 0.toByte())
                            }
                        }

                        override fun onAuthenticationError(code: Int, err: CharSequence?) {
                            biometricPromptActive = false
                            Arrays.fill(keyCopy, 0.toByte())
                            nativePrivateBioResult(0, null, err?.toString() ?: "")
                        }
                    },
                )
            } catch (_: Exception) {
                biometricPromptActive = false
                Arrays.fill(keyCopy, 0.toByte())
                nativePrivateBioResult(0, null, "")
            }
        }
    }

    fun onUnlockPrivateBiometric() {
        if (Build.VERSION.SDK_INT < 28 || !hasPrivateBiometric()) {
            nativePrivateBioResult(3, null, "")
            return
        }
        main.post {
            if (biometricPromptActive) return@post
            try {
                val f = File(filesDir, VAULT_BIO_FILE)
                val all = f.readBytes()
                if (all.size < 1 + 12 + 32 + 16) {
                    onClearPrivateBiometric()
                    nativePrivateBioResult(4, null, uiText("Biometric unlock is no longer set up. Unlock with password"))
                    return@post
                }
                val ivLen = all[0].toInt() and 0xFF
                val iv = all.copyOfRange(1, 1 + ivLen)
                val ct = all.copyOfRange(1 + ivLen, all.size)

                val ks = KeyStore.getInstance("AndroidKeyStore")
                ks.load(null)
                val sk = ks.getKey(VAULT_BIO_ALIAS, null) as? SecretKey
                if (sk == null) {
                    onClearPrivateBiometric()
                    nativePrivateBioResult(4, null, uiText("Biometric unlock is no longer set up. Unlock with password"))
                    return@post
                }
                val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                cipher.init(Cipher.DECRYPT_MODE, sk, GCMParameterSpec(128, iv))

                val prompt = BiometricPrompt.Builder(this)
                    .setTitle(uiText("Unlock Private Library"))
                    .setNegativeButton(uiText("Use Password"), mainExecutor) { _, _ ->
                        biometricPromptActive = false
                        nativePrivateBioResult(3, null, "")
                    }
                    .build()
                biometricPromptActive = true
                prompt.authenticate(
                    BiometricPrompt.CryptoObject(cipher),
                    CancellationSignal(),
                    mainExecutor,
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(res: BiometricPrompt.AuthenticationResult) {
                            biometricPromptActive = false
                            var raw: ByteArray? = null
                            try {
                                val c = res.cryptoObject?.cipher ?: throw IllegalStateException("Missing cipher")
                                raw = c.doFinal(ct)
                                nativePrivateBioResult(2, raw, "")
                            } catch (_: Exception) {
                                onClearPrivateBiometric()
                                nativePrivateBioResult(4, null, uiText("Unlock with password"))
                            } finally {
                                if (raw != null) Arrays.fill(raw, 0.toByte())
                            }
                        }

                        override fun onAuthenticationError(code: Int, err: CharSequence?) {
                            biometricPromptActive = false
                            if (code == BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED ||
                                code == BiometricPrompt.BIOMETRIC_ERROR_CANCELED
                            ) {
                                nativePrivateBioResult(0, null, "")
                            } else {
                                nativePrivateBioResult(3, null, err?.toString() ?: "")
                            }
                        }
                    },
                )
            } catch (_: KeyPermanentlyInvalidatedException) {
                biometricPromptActive = false
                onClearPrivateBiometric()
                nativePrivateBioResult(4, null, uiText("Biometrics changed — enter password"))
            } catch (_: Exception) {
                biometricPromptActive = false
                nativePrivateBioResult(3, null, "")
            }
        }
    }

    private fun showHoloDialog(
        titleText: String,
        bodyViews: List<View>,
        buttons: List<Triple<String, Int, () -> Unit>>,
        secure: Boolean = true,
    ): Dialog {
        val d = resources.displayMetrics.density
        val dlg = Dialog(this)
        dlg.requestWindowFeature(Window.FEATURE_NO_TITLE)
        dlg.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))
        if (secure) {
            dlg.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = GradientDrawable().apply {
                setColor(Color.parseColor("#141414"))
                cornerRadius = 0f
                setStroke((1.5f * d).toInt().coerceAtLeast(1), Color.parseColor("#33B5E5"))
            }
            minimumWidth = (316 * d).toInt()
        }
        val tvTitle = TextView(this).apply {
            text = titleText
            setTextColor(Color.parseColor("#33B5E5"))
            textSize = 16.5f
            typeface = Typeface.DEFAULT_BOLD
            setPadding((18 * d).toInt(), (15 * d).toInt(), (18 * d).toInt(), (12 * d).toInt())
        }
        root.addView(tvTitle)
        root.addView(
            View(this).apply { setBackgroundColor(Color.parseColor("#33B5E5")) },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (2 * d).toInt().coerceAtLeast(1)),
        )

        val body = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding((18 * d).toInt(), (14 * d).toInt(), (18 * d).toInt(), (14 * d).toInt())
        }
        for ((i, v) in bodyViews.withIndex()) {
            val lp = LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT)
            if (i > 0) lp.topMargin = (10 * d).toInt()
            body.addView(v, lp)
        }
        root.addView(body)

        root.addView(
            View(this).apply { setBackgroundColor(Color.parseColor("#2A2A2A")) },
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, d.toInt().coerceAtLeast(1)),
        )
        val btnBar = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
        for ((i, spec) in buttons.withIndex()) {
            if (i > 0) {
                btnBar.addView(
                    View(this).apply { setBackgroundColor(Color.parseColor("#2A2A2A")) },
                    LinearLayout.LayoutParams(d.toInt().coerceAtLeast(1), (46 * d).toInt()),
                )
            }
            val tv = TextView(this).apply {
                text = spec.first
                gravity = Gravity.CENTER
                setTextColor(spec.second)
                textSize = 13f
                typeface = Typeface.DEFAULT_BOLD
                setOnClickListener { spec.third() }
            }
            btnBar.addView(tv, LinearLayout.LayoutParams(0, (46 * d).toInt(), 1f))
        }
        root.addView(btnBar)
        dlg.setContentView(root)
        dlg.show()
        return dlg
    }

    private fun showRestoreDestinationDialog(tmpPath: String) {
        val msg = TextView(this).apply {
            text = uiText("Where should the titles in this backup go?")
            setTextColor(Color.parseColor("#D8D8D8"))
            textSize = 14f
        }
        val ref = arrayOfNulls<Dialog>(1)
        ref[0] = showHoloDialog(
            uiText("Restore backup"),
            listOf(msg),
            listOf(
                Triple(uiText("Cancel"), Color.parseColor("#AAAAAA")) { ref[0]?.dismiss() },
                Triple(uiText("My library"), Color.parseColor("#33B5E5")) {
                    ref[0]?.dismiss()
                    ioPool.execute {
                        nativeToast(uiText("Restoring into your library..."))
                        nativeRestoreBackup(tmpPath, false)
                    }
                },
                Triple(uiText("Private"), Color.parseColor("#99CC00")) {
                    ref[0]?.dismiss()
                    ioPool.execute {
                        nativeRestoreBackup(tmpPath, true)
                    }
                },
            ),
            secure = false,
        )
    }

    // --- Native Rust JNI methods ---

    private external fun nativeInit(activity: MainActivity, dataDir: String, density: Float, textScale: Float)
    private external fun nativePrivateCapabilities(canBio: Boolean, hasBio: Boolean)
    private external fun nativeLiveUpdateStatus(supported: Boolean, enabled: Boolean)
    private external fun nativePrivateBioResult(kind: Int, key32: ByteArray?, err: String)
    private external fun nativeLockPrivateLibrary()
    private external fun nativeInitNpu(
        nativeLibDir: String,
        npuLibDir: String,
        cacheDir: String,
        status: String,
        ready: Boolean,
        chip: Boolean,
    )
    private external fun nativeNpuUpdated(status: String, ready: Boolean)
    private external fun nativeAddonNews(kind: Int, addon: String, a: Long, b: Long, text: String)
    private external fun nativeAppUpdateNews(kind: Int, flag: Boolean, a: Long, b: Long, text: String)
    private external fun nativeSetPackFiles(spec: String)
    private external fun nativeTranslatePackChanged()
    private external fun nativeSurfaceReady(surface: Surface)
    private external fun nativeSurfaceDestroyed()
    private external fun nativeVideoSurfaceReady(surface: Surface)
    private external fun nativeVideoSurfaceDestroyed()
    private external fun nativeSetSystemLook(dark: Boolean, lang: String)
    private external fun nativeSetReduceMotion(on: Boolean)
    private external fun nativeInsets(top: Int, bottom: Int)
    private external fun nativeGestureInsets(left: Int, right: Int)
    private external fun nativeDisplayRate(hz: Float)
    private external fun nativeVsync(frameTimeNanos: Long): Boolean
    private external fun nativeTouch(kind: Int, x: Float, y: Float)
    private external fun nativeTouchUp(x: Float, y: Float, vx: Float, vy: Float)
    private external fun nativePinch(phase: Int, scale: Float, focusX: Float, focusY: Float)
    private external fun nativeBack()
    private external fun nativeStopLibraryCheck()
    private external fun nativeSourcesLoaded(json: String)
    private external fun nativeSourceFeedLoaded(sourceId: Long, page: Int, itemsJson: String, hasNext: Boolean, error: String)
    private external fun nativeSourceFiltersLoaded(sourceId: Long, json: String)
    private external fun nativeExtensionInstalled(pkg: String, ok: Boolean, msg: String)
    private external fun nativeInstalledVersions(json: String)
    private external fun nativeExtensionRemoved(pkg: String, ok: Boolean, msg: String)
    private external fun nativeGlobalSearchLoaded(sourceId: Long, query: String, itemsJson: String, error: String)
    private external fun nativeMangaDetailsLoaded(mangaJson: String, error: String)
    private external fun nativeChaptersLoaded(sourceId: Long, mangaUrl: String, chaptersJson: String, error: String)
    private external fun nativePageListLoaded(sourceId: Long, chapterUrl: String, pagesJson: String, error: String)
    private external fun nativePageImageLoaded(pageKey: String, pageIndex: Int, w: Int, h: Int, rgba: ByteArray)
    private external fun nativeCoverLoaded(coverKey: String, w: Int, h: Int, rgba: ByteArray)
    private external fun nativePageProgress(pageKey: String, pageIndex: Int, percent: Int)
    private external fun nativePageFailed(pageKey: String, pageIndex: Int, error: String)
    private external fun nativeRepoIndexLoaded(repoUrl: String, json: String, error: String)
    private external fun nativeRepoMetaLoaded(repoUrl: String, json: String)
    private external fun nativePromptText(text: String)
    private external fun nativePromptDone()
    private external fun nativeKeyboard(height: Int)
    private external fun nativeInlineSearchChanged(text: String)
    private external fun nativeInlineSearchSubmit(text: String)
    private external fun nativeRestoreBackup(path: String, toPrivate: Boolean)
    private external fun nativeCreateBackup(path: String, isPrivate: Boolean)
    private external fun nativeLocalDirPicked(path: String)
    private external fun nativeAutoBackupFolderPicked(folder: String)
    private external fun nativeQrScanned(code: String)
    private external fun nativeFinishOfflineQrBackup()
    private external fun nativeOpenLanCodePrompt()
    private external fun nativeBlePeerFound(id: String, name: String, rssi: Int)
    private external fun nativeBleConnected(mtu: Int)
    private external fun nativeBleMtuChanged(mtu: Int)
    private external fun nativeBleRx(data: ByteArray)
    private external fun nativeBleError(msg: String)
    private external fun nativeBleDisconnected()
    private external fun nativeChapterDownloadProgress(chapterId: Long, done: Int, total: Int)
    private external fun nativeChapterDownloadDone(chapterId: Long, localDir: String, error: String)
    private external fun nativeToast(msg: String)
    external fun nativeLanCacheFetchCover(url: String, key: String): ByteArray?
    external fun nativeLanCacheFetchPage(sourceId: Long, url: String): ByteArray?
    external fun nativeCloudCacheFetchHlsSegment(epUrl: String, segUrl: String, headersFlat: Array<String>): ByteArray?
    private external fun nativePinCurrentThread(background: Boolean)
    private external fun nativeCloudflareDetected(host: String)
}

/** Where a list's `repo.json` is: beside its index (same rule as the engine's repo_base). */
internal fun repoMetaUrl(repoUrl: String): String {
    val clean = repoUrl.trim().trimEnd('/')
    val last = clean.substringAfterLast('/')
    val base = if (last.endsWith(".pb") || last.endsWith(".json")) clean.substringBeforeLast('/') else clean
    return "$base/repo.json"
}
