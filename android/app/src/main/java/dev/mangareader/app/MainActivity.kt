package dev.mangareader.app

import android.app.Activity
import android.app.Dialog
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import android.webkit.CookieManager
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import eu.kanade.tachiyomi.network.DEFAULT_USER_AGENT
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
    }

    private val main = Handler(Looper.getMainLooper())
    private val ioPool = Executors.newFixedThreadPool(4)
    private lateinit var extHost: ExtensionHost
    private lateinit var scaleDetector: ScaleGestureDetector
    private var pinching = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        extHost = ExtensionHost(applicationContext)
        val density = resources.displayMetrics.density

        scaleDetector = ScaleGestureDetector(this, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
                pinching = true
                nativePinch(0, 1.0f)
                return true
            }
            override fun onScale(detector: ScaleGestureDetector): Boolean {
                nativePinch(1, detector.scaleFactor)
                return true
            }
            override fun onScaleEnd(detector: ScaleGestureDetector) {
                pinching = false
                nativePinch(2, 1.0f)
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

        val surfaceView = object : SurfaceView(this) {
            override fun onTouchEvent(ev: MotionEvent): Boolean {
                scaleDetector.onTouchEvent(ev)
                if (pinching || ev.pointerCount > 1) return true
                val kind = when (ev.actionMasked) {
                    MotionEvent.ACTION_DOWN -> 0
                    MotionEvent.ACTION_MOVE -> 1
                    MotionEvent.ACTION_UP -> 2
                    MotionEvent.ACTION_CANCEL -> 3
                    else -> -1
                }
                if (kind >= 0) {
                    nativeTouch(kind, ev.x, ev.y)
                    return true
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
        setContentView(root)

        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT
            ) { nativeBack() }
        }

        nativeInit(this, filesDir.absolutePath, density)
        onReloadExtensions()
    }

    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        nativeBack()
    }

    override fun onDestroy() {
        nativeSurfaceDestroyed()
        ioPool.shutdownNow()
        super.onDestroy()
    }

    @Deprecated("Handled for SAF folder picker")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_PICK_FOLDER && resultCode == RESULT_OK) {
            val uri = data?.data ?: return
            val path = resolveTreePath(uri.path ?: "")
            if (path.isNotEmpty()) {
                nativeLocalDirPicked(path)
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
        ioPool.execute {
            val (json, hasNext, err) = extHost.fetchSourceFeed(sourceId, feedKind, query, page)
            nativeSourceFeedLoaded(sourceId, page, json, hasNext, err)
        }
    }

    fun onFetchMangaDetails(sourceId: Long, mangaUrl: String) {
        ioPool.execute {
            val (json, err) = extHost.fetchMangaDetails(sourceId, mangaUrl)
            nativeMangaDetailsLoaded(json, err)
        }
    }

    fun onFetchChapters(sourceId: Long, mangaUrl: String) {
        ioPool.execute {
            val (json, err) = extHost.fetchChapters(sourceId, mangaUrl)
            nativeChaptersLoaded(sourceId, mangaUrl, json, err)
        }
    }

    fun onFetchPageList(sourceId: Long, chapterUrl: String) {
        ioPool.execute {
            val (json, err) = extHost.fetchPageList(sourceId, chapterUrl)
            nativePageListLoaded(sourceId, chapterUrl, json, err)
        }
    }

    fun onFetchPageImage(sourceId: Long, pageKey: String, pageIndex: Int, pageUrl: String, imageUrl: String) {
        ioPool.execute {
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

    fun onSetKeepScreenOn(on: Boolean) {
        main.post {
            if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    fun onExitApp() {
        main.post { finish() }
    }

    // --- Native Rust JNI methods ---

    private external fun nativeInit(activity: MainActivity, dataDir: String, density: Float)
    private external fun nativeSurfaceReady(surface: Surface)
    private external fun nativeSurfaceDestroyed()
    private external fun nativeInsets(top: Int, bottom: Int)
    private external fun nativeTouch(kind: Int, x: Float, y: Float)
    private external fun nativePinch(phase: Int, scale: Float)
    private external fun nativeBack()
    private external fun nativeSourcesLoaded(json: String)
    private external fun nativeSourceFeedLoaded(sourceId: Long, page: Int, itemsJson: String, hasNext: Boolean, error: String)
    private external fun nativeMangaDetailsLoaded(mangaJson: String, error: String)
    private external fun nativeChaptersLoaded(sourceId: Long, mangaUrl: String, chaptersJson: String, error: String)
    private external fun nativePageListLoaded(sourceId: Long, chapterUrl: String, pagesJson: String, error: String)
    private external fun nativePageImageLoaded(pageKey: String, pageIndex: Int, w: Int, h: Int, rgba: ByteArray)
    private external fun nativeCoverLoaded(coverKey: String, w: Int, h: Int, rgba: ByteArray)
    private external fun nativeRepoIndexLoaded(json: String, error: String)
    private external fun nativePromptResult(kind: Int, text: String)
    private external fun nativeLocalDirPicked(path: String)
    private external fun nativeToast(msg: String)
}
