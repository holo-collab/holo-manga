package dev.mangareader.app

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.ImageFormat
import android.graphics.Matrix
import android.graphics.SurfaceTexture
import android.graphics.drawable.GradientDrawable
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.util.Size
import android.view.Gravity
import android.view.Surface
import android.view.TextureView
import android.view.View
import android.content.res.ColorStateList
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Full-screen Camera2 QR scanner for pairing with a handheld/desktop over LAN Wi-Fi.
 * Decodes Y-plane frames locally in Rust (`rqrr`) with zero third-party cloud SDKs.
 */
class QrScannerActivity : Activity(), TextureView.SurfaceTextureListener {
    companion object {
        const val EXTRA_QR_CODE = "qr_code"
        const val EXTRA_OFFLINE_BACKUP = "offline_backup"
        private const val REQ_CAMERA = 401
        private const val DECODE_INTERVAL_MS = 120L
        private const val STREAM_DECODE_INTERVAL_MS = 55L

        @JvmStatic
        external fun nativeDecodeQr(yPlane: ByteArray, width: Int, height: Int, rowStride: Int): String?

        @JvmStatic
        external fun nativeQrStreamReset()

        @JvmStatic
        external fun nativeQrStreamStatus(): String

        @JvmStatic
        external fun nativeQrStreamFeed(code: String): String
    }

    private lateinit var preview: TextureView
    private lateinit var statusLabel: TextView
    private lateinit var progressBar: ProgressBar
    private lateinit var manualBtn: TextView
    private val mainHandler = Handler(Looper.getMainLooper())
    private val finished = AtomicBoolean(false)

    private var bgThread: HandlerThread? = null
    private var bgHandler: Handler? = null
    private var camera: CameraDevice? = null
    private var session: CameraCaptureSession? = null
    private var reader: ImageReader? = null
    private var previewSize = Size(1280, 720)
    private var sensorOrientation = 90
    private var lastDecodeMs = 0L
    private var askedCameraPerm = false
    private var streamingOffline = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val d = resources.displayMetrics.density

        val root = FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
        }

        preview = TextureView(this).apply {
            surfaceTextureListener = this@QrScannerActivity
        }
        root.addView(preview, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.MATCH_PARENT,
        ))

        // Semi-transparent top header + instructions
        val topBox = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setBackgroundColor(Color.argb(175, 0, 0, 0))
            setPadding((20 * d).toInt(), (42 * d).toInt(), (20 * d).toInt(), (18 * d).toInt())
        }
        topBox.addView(TextView(this).apply {
            text = uiText("Scan QR code")
            setTextColor(Color.WHITE)
            textSize = 18f
            gravity = Gravity.CENTER
        })
        statusLabel = TextView(this).apply {
            text = uiText("Point camera at the QR code on the other device")
            setTextColor(Color.parseColor("#B8B8B8"))
            textSize = 13f
            gravity = Gravity.CENTER
            setPadding(0, (6 * d).toInt(), 0, 0)
        }
        topBox.addView(statusLabel)
        progressBar = ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal).apply {
            max = 100
            progress = 0
            progressTintList = ColorStateList.valueOf(Color.parseColor("#33B5E5"))
            progressBackgroundTintList = ColorStateList.valueOf(Color.parseColor("#44FFFFFF"))
            visibility = View.GONE
        }
        topBox.addView(progressBar, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT,
            (10 * d).toInt().coerceAtLeast(6),
        ).apply {
            topMargin = (10 * d).toInt()
        })
        root.addView(topBox, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.WRAP_CONTENT,
            Gravity.TOP,
        ))

        // Crisp Holo cyan reticle square
        val boxSide = (240 * d).toInt()
        val reticle = View(this).apply {
            background = GradientDrawable().apply {
                setColor(Color.TRANSPARENT)
                setStroke((3 * d).toInt().coerceAtLeast(2), Color.parseColor("#33B5E5"))
                cornerRadius = 10 * d
            }
        }
        root.addView(reticle, FrameLayout.LayoutParams(boxSide, boxSide, Gravity.CENTER))

        // Bottom controls: Enter code manually + Cancel
        val botBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
            setBackgroundColor(Color.argb(190, 0, 0, 0))
            setPadding((16 * d).toInt(), (16 * d).toInt(), (16 * d).toInt(), (28 * d).toInt())
        }
        manualBtn = TextView(this).apply {
            text = uiText("Enter code manually")
            setTextColor(Color.parseColor("#33B5E5"))
            textSize = 15f
            gravity = Gravity.CENTER
            setPadding((12 * d).toInt(), (12 * d).toInt(), (12 * d).toInt(), (12 * d).toInt())
            setOnClickListener {
                if (streamingOffline) {
                    runCatching { nativeQrStreamReset() }
                    streamingOffline = false
                    progressBar.visibility = View.GONE
                    progressBar.progress = 0
                    statusLabel.text = uiText("Point camera at the QR code on the other device")
                    text = uiText("Enter code manually")
                } else if (finished.compareAndSet(false, true)) {
                    setResult(RESULT_FIRST_USER)
                    finish()
                }
            }
        }
        val cancelBtn = TextView(this).apply {
            text = uiText("Cancel")
            setTextColor(Color.WHITE)
            textSize = 15f
            gravity = Gravity.CENTER
            setPadding((12 * d).toInt(), (12 * d).toInt(), (12 * d).toInt(), (12 * d).toInt())
            setOnClickListener {
                if (finished.compareAndSet(false, true)) {
                    setResult(RESULT_CANCELED)
                    finish()
                }
            }
        }
        botBar.addView(manualBtn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        botBar.addView(cancelBtn, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
        root.addView(botBar, FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.WRAP_CONTENT,
            Gravity.BOTTOM,
        ))

        setContentView(root)

        // Preserve partial multi-QR scan progress if the scanner was accidentally closed.
        val existing = runCatching { nativeQrStreamStatus() }.getOrDefault("")
        if (existing.startsWith("PROGRESS:")) {
            val parts = existing.split(':')
            val solved = parts.getOrNull(1)?.toIntOrNull() ?: 0
            val total = parts.getOrNull(2)?.toIntOrNull() ?: 1
            if (solved > 0 && total > 0) {
                streamingOffline = true
                val pct = (solved * 100 / total).coerceIn(0, 100)
                progressBar.visibility = View.VISIBLE
                progressBar.max = total
                progressBar.progress = solved.coerceIn(0, total)
                statusLabel.text = "Resuming offline backup: $solved / $total ($pct%)"
                manualBtn.text = uiText("Reset scan")
            }
        }
    }

    override fun onResume() {
        super.onResume()
        startBgThread()
        if (checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            if (!askedCameraPerm) {
                askedCameraPerm = true
                requestPermissions(arrayOf(Manifest.permission.CAMERA), REQ_CAMERA)
            } else {
                statusLabel.text = uiText("Camera permission denied. Use manual code below.")
            }
        } else if (preview.isAvailable) {
            openCamera()
        }
    }

    override fun onPause() {
        closeCamera()
        stopBgThread()
        super.onPause()
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_CAMERA) {
            if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
                if (preview.isAvailable) openCamera()
            } else {
                statusLabel.text = uiText("Camera permission denied. Use manual code below.")
            }
        }
    }

    override fun onSurfaceTextureAvailable(surface: SurfaceTexture, width: Int, height: Int) {
        configureTransform(width, height)
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            openCamera()
        }
    }

    override fun onSurfaceTextureSizeChanged(surface: SurfaceTexture, width: Int, height: Int) {
        configureTransform(width, height)
    }

    override fun onSurfaceTextureDestroyed(surface: SurfaceTexture): Boolean = true

    override fun onSurfaceTextureUpdated(surface: SurfaceTexture) {}

    private fun startBgThread() {
        if (bgThread != null) return
        val t = HandlerThread("holo-qr-camera")
        t.start()
        bgThread = t
        bgHandler = Handler(t.looper)
    }

    private fun stopBgThread() {
        bgThread?.quitSafely()
        runCatching { bgThread?.join(500) }
        bgThread = null
        bgHandler = null
    }

    private fun chooseSize(choices: Array<Size>): Size {
        val sorted = choices.sortedBy { kotlin.math.abs(it.width * it.height - 1280 * 720) }
        return sorted.firstOrNull { it.width >= 480 && it.height >= 480 && it.width <= 1920 }
            ?: sorted.firstOrNull()
            ?: Size(640, 480)
    }

    private fun configureTransform(viewW: Int, viewH: Int) {
        if (viewW <= 0 || viewH <= 0) return
        val matrix = Matrix()
        val displayRot = if (android.os.Build.VERSION.SDK_INT >= 30) {
            display?.rotation ?: Surface.ROTATION_0
        } else {
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay.rotation
        }
        val rotDeg = when (displayRot) {
            Surface.ROTATION_90 -> 90
            Surface.ROTATION_180 -> 180
            Surface.ROTATION_270 -> 270
            else -> 0
        }
        val cx = viewW / 2f
        val cy = viewH / 2f
        val swapped = (sensorOrientation + rotDeg) % 180 != 0
        val bufW = (if (swapped) previewSize.height else previewSize.width).toFloat()
        val bufH = (if (swapped) previewSize.width else previewSize.height).toFloat()
        if (bufW <= 0f || bufH <= 0f) return
        if (rotDeg == 90 || rotDeg == 270) {
            val scale = maxOf(viewH / previewSize.height.toFloat(), viewW / previewSize.width.toFloat())
            val sx = (previewSize.width * scale) / viewW
            val sy = (previewSize.height * scale) / viewH
            matrix.setScale(sx, sy, cx, cy)
            matrix.postRotate((360 - rotDeg).toFloat(), cx, cy)
        } else {
            val scale = maxOf(viewW / bufW, viewH / bufH)
            val sx = (bufW * scale) / viewW
            val sy = (bufH * scale) / viewH
            matrix.setScale(sx, sy, cx, cy)
            if (rotDeg == 180) {
                matrix.postRotate(180f, cx, cy)
            }
        }
        preview.setTransform(matrix)
    }

    private fun openCamera() {
        if (camera != null || finished.get()) return
        val mgr = getSystemService(Context.CAMERA_SERVICE) as? CameraManager ?: return
        val handler = bgHandler ?: return
        try {
            val camId = mgr.cameraIdList.firstOrNull { id ->
                mgr.getCameraCharacteristics(id).get(CameraCharacteristics.LENS_FACING) == CameraCharacteristics.LENS_FACING_BACK
            } ?: mgr.cameraIdList.firstOrNull()
            if (camId == null) {
                statusLabel.text = uiText("No camera found. Use manual code below.")
                return
            }
            val chars = mgr.getCameraCharacteristics(camId)
            sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 90
            val map = chars.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
            val yuvSizes = map?.getOutputSizes(ImageFormat.YUV_420_888) ?: arrayOf(Size(1280, 720))
            previewSize = chooseSize(yuvSizes)
            mainHandler.post { configureTransform(preview.width, preview.height) }

            reader = ImageReader.newInstance(previewSize.width, previewSize.height, ImageFormat.YUV_420_888, 2).apply {
                setOnImageAvailableListener({ r ->
                    val img = r.acquireLatestImage() ?: return@setOnImageAvailableListener
                    try {
                        if (finished.get()) return@setOnImageAvailableListener
                        val now = System.currentTimeMillis()
                        val interval = if (streamingOffline) STREAM_DECODE_INTERVAL_MS else DECODE_INTERVAL_MS
                        if (now - lastDecodeMs < interval) return@setOnImageAvailableListener
                        lastDecodeMs = now
                        val plane = img.planes.firstOrNull() ?: return@setOnImageAvailableListener
                        val buf = plane.buffer
                        val yBytes = ByteArray(buf.remaining())
                        buf.get(yBytes)
                        val decoded = nativeDecodeQr(yBytes, img.width, img.height, plane.rowStride)
                        if (!decoded.isNullOrEmpty()) {
                            if (decoded.startsWith("HQ1:")) {
                                streamingOffline = true
                                val res = runCatching { nativeQrStreamFeed(decoded) }.getOrDefault("")
                                if (res == "DONE") {
                                    if (finished.compareAndSet(false, true)) {
                                        mainHandler.post {
                                            progressBar.visibility = View.VISIBLE
                                            progressBar.progress = progressBar.max
                                            statusLabel.text = uiText("Scan complete! Restoring backup...")
                                            mainHandler.postDelayed({
                                                setResult(RESULT_OK, Intent().putExtra(EXTRA_OFFLINE_BACKUP, true))
                                                finish()
                                            }, 140L)
                                        }
                                    }
                                } else if (res.startsWith("PROGRESS:")) {
                                    val parts = res.split(':')
                                    val solved = parts.getOrNull(1)?.toIntOrNull() ?: 0
                                    val total = parts.getOrNull(2)?.toIntOrNull() ?: 1
                                    val pct = if (total > 0) (solved * 100 / total).coerceIn(0, 100) else 0
                                    mainHandler.post {
                                        progressBar.visibility = View.VISIBLE
                                        progressBar.max = total.coerceAtLeast(1)
                                        progressBar.progress = solved.coerceIn(0, progressBar.max)
                                        statusLabel.text = "Receiving offline backup: $solved / $total ($pct%)"
                                        manualBtn.text = uiText("Reset scan")
                                    }
                                }
                            } else if (!streamingOffline && finished.compareAndSet(false, true)) {
                                mainHandler.post {
                                    setResult(RESULT_OK, Intent().putExtra(EXTRA_QR_CODE, decoded))
                                    finish()
                                }
                            }
                        }
                    } catch (_: Throwable) {
                    } finally {
                        img.close()
                    }
                }, handler)
            }

            mgr.openCamera(camId, object : CameraDevice.StateCallback() {
                override fun onOpened(dev: CameraDevice) {
                    if (finished.get()) {
                        dev.close()
                        return
                    }
                    camera = dev
                    startPreviewSession(dev)
                }

                override fun onDisconnected(dev: CameraDevice) {
                    dev.close()
                    if (camera === dev) camera = null
                }

                override fun onError(dev: CameraDevice, error: Int) {
                    dev.close()
                    if (camera === dev) camera = null
                    mainHandler.post {
                        statusLabel.text = uiText("Camera error ({error}). Use manual code below.").replace("{error}", error.toString())
                    }
                }
            }, handler)
        } catch (_: SecurityException) {
            statusLabel.text = uiText("Camera permission denied. Use manual code below.")
        } catch (_: Throwable) {
            statusLabel.text = uiText("Camera unavailable. Use manual code below.")
        }
    }

    private fun startPreviewSession(dev: CameraDevice) {
        val st = preview.surfaceTexture ?: return
        val r = reader ?: return
        val handler = bgHandler ?: return
        st.setDefaultBufferSize(previewSize.width, previewSize.height)
        val previewSurface = Surface(st)
        val analysisSurface = r.surface
        try {
            val req = dev.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW).apply {
                addTarget(previewSurface)
                addTarget(analysisSurface)
                set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
            }
            @Suppress("DEPRECATION")
            dev.createCaptureSession(
                listOf(previewSurface, analysisSurface),
                object : CameraCaptureSession.StateCallback() {
                    override fun onConfigured(s: CameraCaptureSession) {
                        if (camera !== dev || finished.get()) return
                        session = s
                        runCatching { s.setRepeatingRequest(req.build(), null, handler) }
                    }

                    override fun onConfigureFailed(s: CameraCaptureSession) {
                        mainHandler.post {
                            statusLabel.text = uiText("Camera unavailable. Use manual code below.")
                        }
                    }
                },
                handler,
            )
        } catch (_: Throwable) {
            mainHandler.post {
                statusLabel.text = uiText("Camera unavailable. Use manual code below.")
            }
        }
    }

    private fun closeCamera() {
        runCatching { session?.close() }
        session = null
        runCatching { camera?.close() }
        camera = null
        runCatching { reader?.close() }
        reader = null
    }
}
