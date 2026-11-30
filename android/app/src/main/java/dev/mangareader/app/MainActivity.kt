package dev.mangareader.app

import android.app.Activity
import android.app.Dialog
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.TextWatcher
import android.view.Gravity
import android.view.MotionEvent
import android.view.ScaleGestureDetector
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
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import eu.kanade.tachiyomi.network.DEFAULT_USER_AGENT
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors

/**
 * Thin Android host for Holo Manga (`manga-reader-rs`):
 * - Full-screen Rust OpenGL ES 3.0 SurfaceView (Dark Holo Library + 120Hz GPU Manga Reader)
 * - Mihon / Tachiyomi ExtensionHost (runs real extension APKs on IO thread pool)
 * - Built-in Cloudflare WebView solver sharing CookieManager with OkHttp
 */
class MainActivity : Activity() {
    companion object {
        init {
            System.loadLibrary("mangareader")
        }
        private const val REQ_PICK_FOLDER = 301
        private const val REQ_RESTORE_BACKUP = 302
        private const val REQ_CREATE_BACKUP = 303
    }

    private val main = Handler(Looper.getMainLooper())
    // Dedicated pools so reading pages NEVER waits behind covers or library sync,
    // while ExtensionHost enforces safe per-source rate limits (1/source updates, 3/source pages).
    private val ioPool = Executors.newFixedThreadPool(4)
    private val pagePool = Executors.newFixedThreadPool(4)
    private val updatePool = Executors.newFixedThreadPool(6)
    private val searchPool = Executors.newFixedThreadPool(6)
    private val downloadPool = Executors.newFixedThreadPool(3)
    private lateinit var extHost: ExtensionHost
    private lateinit var scaleDetector: ScaleGestureDetector
    private lateinit var inlineSearch: EditText
    private var suppressSearchCallback = false
    private var pendingBackupSaveUri: Uri? = null
    private var pinching = false
    private var wasMultiTouch = false
    private var velocityTracker: VelocityTracker? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        extHost = ExtensionHost(applicationContext)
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

        val root = FrameLayout(this).apply {
            setBackgroundColor(Color.parseColor("#0C0C0C"))
            setOnApplyWindowInsetsListener { v, insets ->
                if (Build.VERSION.SDK_INT >= 30) {
                    val i = insets.getInsets(
                        android.view.WindowInsets.Type.systemBars()
                            or android.view.WindowInsets.Type.displayCutout()
                    )
                    nativeInsets(i.top, i.bottom)
                } else {
                    @Suppress("DEPRECATION")
                    nativeInsets(insets.stableInsetTop, insets.stableInsetBottom)
                }
                v.onApplyWindowInsets(insets)
            }
        }

        val maxFlingVel = ViewConfiguration.get(this).scaledMaximumFlingVelocity.toFloat()
        val surfaceView = object : SurfaceView(this) {
            override fun onTouchEvent(ev: MotionEvent): Boolean {
                scaleDetector.onTouchEvent(ev)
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
                    MotionEvent.ACTION_CANCEL -> {
                        velocityTracker?.recycle()
                        velocityTracker = null
                        nativeTouch(3, ev.x, ev.y)
                        return true
                    }
                }
                return super.onTouchEvent(ev)
            }
        }
        surfaceView.holder.addCallback(object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) {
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
        setContentView(root)

        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT
            ) { nativeBack() }
        }

        nativeInit(this, filesDir.absolutePath, density)
        nativeInitNpu(
            applicationInfo.nativeLibraryDir,
            NpuRuntime.npuDir(this).absolutePath,
            NpuRuntime.cacheDir(this).absolutePath,
            NpuRuntime.statusSummary(this),
            NpuRuntime.isInstalled(this),
        )
        onReloadExtensions()
        handleBackupIntent(intent)
    }

    override fun onNewIntent(intent: Intent?) {
        super.onNewIntent(intent)
        if (intent != null) handleBackupIntent(intent)
    }

    private fun handleBackupIntent(intent: Intent) {
        val path = intent.getStringExtra("restore_backup")
        if (!path.isNullOrBlank() && File(path).isFile) {
            ioPool.execute { nativeRestoreBackup(path) }
        }
    }

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        nativeBack()
    }

    override fun onDestroy() {
        nativeSurfaceDestroyed()
        ioPool.shutdownNow()
        pagePool.shutdownNow()
        updatePool.shutdownNow()
        searchPool.shutdownNow()
        downloadPool.shutdownNow()
        super.onDestroy()
    }

    @Deprecated("Handled for SAF pickers")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        when (requestCode) {
            REQ_PICK_FOLDER -> {
                val path = resolveTreePath(uri.path ?: "")
                if (path.isNotEmpty()) {
                    nativeLocalDirPicked(path)
                }
            }
            REQ_RESTORE_BACKUP -> {
                ioPool.execute {
                    try {
                        val tmp = File(cacheDir, "restore_import.tachibk")
                        contentResolver.openInputStream(uri)?.use { inp ->
                            tmp.outputStream().use { out -> inp.copyTo(out) }
                        }
                        nativeToast("Restoring .tachibk backup...")
                        nativeRestoreBackup(tmp.absolutePath)
                    } catch (t: Throwable) {
                        nativeToast("Restore failed: ${t.message}")
                    }
                }
            }
            REQ_CREATE_BACKUP -> {
                pendingBackupSaveUri = uri
                val tmp = File(cacheDir, "export_backup.tachibk")
                ioPool.execute {
                    nativeToast("Creating .tachibk backup...")
                    nativeCreateBackup(tmp.absolutePath)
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
        ioPool.execute {
            val json = extHost.reloadExtensions()
            nativeSourcesLoaded(json)
        }
    }

    fun onFetchSourceFeed(sourceId: Long, feedKind: Int, query: String, page: Int) {
        searchPool.execute {
            val (json, hasNext, err) = extHost.fetchSourceFeed(sourceId, feedKind, query, page)
            nativeSourceFeedLoaded(sourceId, page, json, hasNext, err)
        }
    }

    fun onFetchMangaDetails(sourceId: Long, mangaUrl: String) {
        updatePool.execute {
            val (json, err) = extHost.fetchMangaDetails(sourceId, mangaUrl)
            nativeMangaDetailsLoaded(json, err)
        }
    }

    fun onFetchChapters(sourceId: Long, mangaUrl: String) {
        updatePool.execute {
            val (json, err) = extHost.fetchChapters(sourceId, mangaUrl)
            nativeChaptersLoaded(sourceId, mangaUrl, json, err)
        }
    }

    fun onFetchPageList(sourceId: Long, chapterUrl: String) {
        pagePool.execute {
            val (json, err) = extHost.fetchPageList(sourceId, chapterUrl)
            nativePageListLoaded(sourceId, chapterUrl, json, err)
        }
    }

    fun onFetchPageImage(sourceId: Long, pageKey: String, pageIndex: Int, pageUrl: String, imageUrl: String) {
        pagePool.execute {
            val img = extHost.fetchPageImageRgba(sourceId, pageIndex, pageUrl, imageUrl)
            if (img != null) {
                nativePageImageLoaded(pageKey, pageIndex, img.first, img.second, img.third)
            }
        }
    }

    fun onFetchCoverImage(sourceId: Long, coverKey: String, url: String) {
        ioPool.execute {
            val img = extHost.fetchCoverRgba(sourceId, url)
            if (img != null) {
                nativeCoverLoaded(coverKey, img.first, img.second, img.third)
            }
        }
    }

    fun onFetchRepoIndex(repoUrl: String) {
        ioPool.execute {
            val (json, err) = extHost.fetchRepoIndex(repoUrl)
            nativeRepoIndexLoaded(json, err)
        }
    }

    fun onInstallExtension(apkUrl: String, pkgName: String) {
        ioPool.execute {
            val (ok, msg) = extHost.installPrivateExtension(apkUrl, pkgName)
            nativeToast(msg)
            if (ok) {
                val json = extHost.reloadExtensions()
                nativeSourcesLoaded(json)
            }
        }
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
            }
            val done = TextView(this).apply {
                text = "DONE"
                setTextColor(Color.parseColor("#F5F5F5"))
                textSize = 14f
                typeface = Typeface.DEFAULT_BOLD
                setPadding((14 * d).toInt(), (6 * d).toInt(), (6 * d).toInt(), (6 * d).toInt())
            }
            bar.addView(tv, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
            bar.addView(done)
            val div = View(this).apply { setBackgroundColor(Color.parseColor("#33B5E5")) }
            val wv = WebView(this).apply {
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.userAgentString = DEFAULT_USER_AGENT
                CookieManager.getInstance().setAcceptCookie(true)
                CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
                webViewClient = WebViewClient()
                loadUrl(url)
            }
            done.setOnClickListener {
                CookieManager.getInstance().flush()
                wv.destroy()
                dlg.dismiss()
            }
            box.addView(bar)
            box.addView(div, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (2 * d).toInt()))
            box.addView(wv, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))
            dlg.setContentView(box)
            dlg.setOnDismissListener {
                CookieManager.getInstance().flush()
            }
            dlg.show()
        }
    }

    fun onShowTextPrompt(kind: Int, title: String, hint: String, initial: String) {
        main.post {
            val d = resources.displayMetrics.density
            val dlg = Dialog(this)
            dlg.requestWindowFeature(Window.FEATURE_NO_TITLE)
            dlg.window?.setBackgroundDrawable(ColorDrawable(Color.TRANSPARENT))

            val box = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                background = GradientDrawable().apply {
                    setColor(Color.parseColor("#161616"))
                    cornerRadius = 4 * d
                    setStroke((1.5f * d).toInt().coerceAtLeast(1), Color.parseColor("#33B5E5"))
                }
                minimumWidth = (310 * d).toInt()
            }
            val tvTitle = TextView(this).apply {
                text = title
                setTextColor(Color.parseColor("#33B5E5"))
                textSize = 17f
                typeface = Typeface.DEFAULT_BOLD
                setPadding((18 * d).toInt(), (14 * d).toInt(), (18 * d).toInt(), (12 * d).toInt())
            }
            box.addView(tvTitle)
            box.addView(
                View(this).apply { setBackgroundColor(Color.parseColor("#33B5E5")) },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, (2 * d).toInt())
            )
            val et = EditText(this).apply {
                isSingleLine = true
                this.hint = hint
                setText(initial)
                setHintTextColor(Color.parseColor("#808080"))
                setTextColor(Color.parseColor("#F5F5F5"))
                textSize = 15f
                setPadding((12 * d).toInt(), (10 * d).toInt(), (12 * d).toInt(), (10 * d).toInt())
                background = GradientDrawable().apply {
                    setColor(Color.parseColor("#222222"))
                    cornerRadius = 3 * d
                    setStroke(d.toInt().coerceAtLeast(1), Color.parseColor("#3B3B3B"))
                }
            }
            val body = LinearLayout(this).apply {
                orientation = LinearLayout.VERTICAL
                setPadding((16 * d).toInt(), (14 * d).toInt(), (16 * d).toInt(), (14 * d).toInt())
                addView(et)
            }
            box.addView(body)
            box.addView(
                View(this).apply { setBackgroundColor(Color.parseColor("#2A2A2A")) },
                LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, d.toInt().coerceAtLeast(1))
            )
            val btns = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
            val bCancel = TextView(this).apply {
                text = "CANCEL"
                setTextColor(Color.parseColor("#BDBDBD"))
                textSize = 14f
                typeface = Typeface.DEFAULT_BOLD
                gravity = Gravity.CENTER
                setOnClickListener { dlg.dismiss() }
            }
            val bOk = TextView(this).apply {
                text = "OK"
                setTextColor(Color.parseColor("#33B5E5"))
                textSize = 14f
                typeface = Typeface.DEFAULT_BOLD
                gravity = Gravity.CENTER
                setOnClickListener {
                    val value = et.text.toString().trim()
                    dlg.dismiss()
                    nativePromptResult(kind, value)
                }
            }
            btns.addView(bCancel, LinearLayout.LayoutParams(0, (46 * d).toInt(), 1f))
            btns.addView(
                View(this).apply { setBackgroundColor(Color.parseColor("#2A2A2A")) },
                LinearLayout.LayoutParams(d.toInt().coerceAtLeast(1), (46 * d).toInt())
            )
            btns.addView(bOk, LinearLayout.LayoutParams(0, (46 * d).toInt(), 1f))
            box.addView(btns)
            dlg.setContentView(box)
            dlg.show()
        }
    }

    fun onFetchGlobalSearch(sourceId: Long, query: String) {
        searchPool.execute {
            val (json, _, _) = extHost.fetchSourceFeed(sourceId, 2, query, 1)
            nativeGlobalSearchLoaded(sourceId, json)
        }
    }

    fun onCopyToClipboard(label: String, text: String) {
        main.post {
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
                    cornerRadius = 4 * d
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
            val tvHint = TextView(this).apply {
                text = "Long-press & drag handles to copy any part of the text"
                setTextColor(Color.parseColor("#8A8A8A"))
                textSize = 11.5f
                setPadding((18 * d).toInt(), 0, (18 * d).toInt(), (10 * d).toInt())
            }
            box.addView(tvTitle)
            box.addView(tvHint)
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
                text = "COPY ALL"
                gravity = Gravity.CENTER
                setTextColor(Color.parseColor("#33B5E5"))
                textSize = 13.5f
                typeface = Typeface.DEFAULT_BOLD
                setOnClickListener {
                    onCopyToClipboard("manga info", body)
                    nativeToast("Copied all text")
                    dlg.dismiss()
                }
            }
            val bClose = TextView(this).apply {
                text = "CLOSE"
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

    fun onShowInlineSearch(
        show: Boolean,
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
                inlineSearch.requestFocus()
                imm?.showSoftInput(inlineSearch, InputMethodManager.SHOW_IMPLICIT)
            } else {
                imm?.hideSoftInputFromWindow(inlineSearch.windowToken, 0)
                inlineSearch.clearFocus()
                inlineSearch.visibility = View.GONE
            }
        }
    }

    fun onPickLocalFolder() {
        main.post {
            try {
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_PICK_FOLDER)
            } catch (_: Throwable) {
                nativeToast("Cannot open folder picker")
            }
        }
    }

    fun onPickBackupToRestore() {
        main.post {
            try {
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "*/*"
                }
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_RESTORE_BACKUP)
            } catch (_: Throwable) {
                nativeToast("Cannot open file picker")
            }
        }
    }

    fun onPickBackupToCreate() {
        main.post {
            try {
                val stamp = SimpleDateFormat("yyyy-MM-dd_HH-mm", Locale.US).format(Date())
                val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = "application/octet-stream"
                    putExtra(Intent.EXTRA_TITLE, "holo_manga_$stamp.tachibk")
                }
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQ_CREATE_BACKUP)
            } catch (_: Throwable) {
                nativeToast("Cannot open backup save picker")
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
                nativeToast("Failed saving backup: ${t.message}")
            }
        }
    }

    fun onClearCoverCache() {
        ioPool.execute { extHost.clearCoverCache() }
    }

    fun onDownloadChapter(sourceId: Long, mangaId: Long, chapterId: Long, chapterUrl: String, chapterName: String) {
        downloadPool.execute {
            val (localDir, err) = extHost.downloadChapter(sourceId, mangaId, chapterId, chapterUrl) { done, total ->
                nativeChapterDownloadProgress(chapterId, done, total)
            }
            nativeChapterDownloadDone(chapterId, localDir, err)
        }
    }

    fun onClearAllDownloads() {
        ioPool.execute { extHost.clearAllDownloads() }
    }

    fun onSetKeepScreenOn(on: Boolean) {
        main.post {
            if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    fun onExitApp() {
        main.post { finish() }
    }

    fun onInstallNpuRuntime() {
        ioPool.execute {
            val (ok, msg) = NpuRuntime.installFromMaven(this) { status ->
                nativeToast(status)
            }
            nativeNpuUpdated(
                if (ok) NpuRuntime.statusSummary(this) else msg,
                NpuRuntime.isInstalled(this),
            )
            nativeToast(msg)
        }
    }

    // --- Native Rust JNI methods ---

    private external fun nativeInit(activity: MainActivity, dataDir: String, density: Float)
    private external fun nativeInitNpu(
        nativeLibDir: String,
        npuLibDir: String,
        cacheDir: String,
        status: String,
        ready: Boolean,
    )
    private external fun nativeNpuUpdated(status: String, ready: Boolean)
    private external fun nativeSurfaceReady(surface: Surface)
    private external fun nativeSurfaceDestroyed()
    private external fun nativeInsets(top: Int, bottom: Int)
    private external fun nativeTouch(kind: Int, x: Float, y: Float)
    private external fun nativeTouchUp(x: Float, y: Float, vx: Float, vy: Float)
    private external fun nativePinch(phase: Int, scale: Float, focusX: Float, focusY: Float)
    private external fun nativeBack()
    private external fun nativeSourcesLoaded(json: String)
    private external fun nativeSourceFeedLoaded(sourceId: Long, page: Int, itemsJson: String, hasNext: Boolean, error: String)
    private external fun nativeGlobalSearchLoaded(sourceId: Long, itemsJson: String)
    private external fun nativeMangaDetailsLoaded(mangaJson: String, error: String)
    private external fun nativeChaptersLoaded(sourceId: Long, mangaUrl: String, chaptersJson: String, error: String)
    private external fun nativePageListLoaded(sourceId: Long, chapterUrl: String, pagesJson: String, error: String)
    private external fun nativePageImageLoaded(pageKey: String, pageIndex: Int, w: Int, h: Int, rgba: ByteArray)
    private external fun nativeCoverLoaded(coverKey: String, w: Int, h: Int, rgba: ByteArray)
    private external fun nativeRepoIndexLoaded(json: String, error: String)
    private external fun nativePromptResult(kind: Int, text: String)
    private external fun nativeInlineSearchChanged(text: String)
    private external fun nativeInlineSearchSubmit(text: String)
    private external fun nativeRestoreBackup(path: String)
    private external fun nativeCreateBackup(path: String)
    private external fun nativeLocalDirPicked(path: String)
    private external fun nativeChapterDownloadProgress(chapterId: Long, done: Int, total: Int)
    private external fun nativeChapterDownloadDone(chapterId: Long, localDir: String, error: String)
    private external fun nativeToast(msg: String)
}
