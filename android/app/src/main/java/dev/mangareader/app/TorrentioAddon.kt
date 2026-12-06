package dev.mangareader.app

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.Log
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/**
 * The optional Torrentio add-on, Android side: downloads its library file from the project's
 * release, checks it, loads it, starts and stops it, and keeps it told about the connection.
 *
 * The app holds no torrent code. The file is a separate program the person chose to download;
 * everything the app says to it is plain http to 127.0.0.1 (see [TorrentioClient]).
 */
object TorrentioAddon {
    private const val TAG = "HoloTorrentio"

    /** The text that stands where the release's sum goes until the file is published. */
    const val PLACEHOLDER = "FILL-IN-AT-RELEASE"

    const val BASE = "https://github.com/holo-collab/holo-manga-torrentio/releases/download/v0.1.0/"

    // RELEASE VALUES BEGIN: the only place; a release build refuses to be made while the sum is the placeholder
    // (see checkTorrentioRelease in app/build.gradle.kts; HOLO_TORRENTIO_UNPUBLISHED=1 skips that check, and the
    // app then refuses to download rather than load an unchecked file).
    val FILE = TranslatePack.PackFile("libholo_torrentio-android-arm64.so", 0L, "FILL-IN-AT-RELEASE")
    // RELEASE VALUES END

    /** The add-on's folder: its file and, under `data`, everything it keeps. */
    fun dirIn(filesDir: File): File = File(filesDir, "addons/torrentio")
    fun dir(ctx: Context): File = dirIn(ctx.filesDir)
    private fun dataDir(ctx: Context): File = File(dir(ctx), "data")

    /** True once the release's size and sum are filled in (or a test override gives them). */
    fun published(pin: TranslatePack.PackFile): Boolean = pin.sha256 != PLACEHOLDER

    /** The file to expect: the release's, or a test's `size:sha256` for the same name. Null if the override is not that. */
    fun pinFor(file: TranslatePack.PackFile, override: String?): TranslatePack.PackFile? {
        if (override.isNullOrBlank()) return file
        val (size, sum) = override.trim().split(':').let { (it.getOrNull(0) ?: "") to (it.getOrNull(1) ?: "") }
        val n = size.toLongOrNull() ?: return null
        if (n <= 0 || !Regex("[0-9a-f]{64}").matches(sum)) return null
        return file.copy(size = n, sha256 = sum)
    }

    /** Where to download from: the release, or a test server given with `setprop debug.holo.torrentio_base`. */
    fun baseFor(override: String?): String {
        val o = override?.trim().orEmpty()
        if (o.isEmpty()) return BASE
        return if (o.endsWith("/")) o else "$o/"
    }

    /** A debug property of the phone (the test hooks), or null. */
    private fun sysProp(name: String): String? = try {
        val p = Runtime.getRuntime().exec(arrayOf("getprop", name))
        val s = p.inputStream.bufferedReader().readText().trim()
        p.waitFor(2, TimeUnit.SECONDS)
        s.ifEmpty { null }
    } catch (_: Exception) {
        null
    }

    private fun pin(): TranslatePack.PackFile? = pinFor(FILE, sysProp("debug.holo.torrentio_pin"))

    class Started(val port: Int, val secret: String, val version: String) {
        val base: String get() = "http://127.0.0.1:$port/$secret"
    }

    /** The add-on's first line: its port and secret, or the sentence saying why it could not start. */
    fun parseStart(line: String): Result<Started> = try {
        val o = JSONObject(line)
        val err = o.optString("error")
        val port = o.optInt("port", 0)
        val secret = o.optString("secret")
        when {
            err.isNotEmpty() -> Result.failure(IllegalStateException(err))
            port <= 0 || secret.isEmpty() -> Result.failure(IllegalStateException("The add-on did not say where it is."))
            else -> Result.success(Started(port, secret, o.optString("version")))
        }
    } catch (e: Exception) {
        Result.failure(IllegalStateException("The add-on gave an answer the app could not read."))
    }

    /** Keeps the downloaded file only if its size and sum are right, and read-only (Android loads no other code). */
    fun install(dir: File, pin: TranslatePack.PackFile, bytes: InputStream, onBytes: (Long) -> Unit = {}): Boolean {
        val file = File(dir, pin.name)
        file.setWritable(true)
        if (!TranslatePack.install(dir, pin, bytes, onBytes)) return false
        file.setReadOnly()
        return true
    }

    /** The file is there with the right size and sum. */
    fun present(dir: File, pin: TranslatePack.PackFile): Boolean = TranslatePack.isIntact(dir, pin)

    /** The file is downloaded and whole (what the Add-ons row calls "here"). */
    fun isIntact(ctx: Context): Boolean {
        val pin = pin() ?: return false
        return published(pin) && present(dir(ctx), pin)
    }

    /** What the add-on takes on this phone: its file and everything it keeps. */
    fun diskBytes(ctx: Context): Long = dirBytes(dir(ctx))

    const val CANCELLED = "cancelled"

    /** Downloads the file, shows its progress, keeps it only if the sum is right. Returns (ok, message for the person). */
    fun download(ctx: Context, cancel: AtomicBoolean, progress: (Long, Long) -> Unit): Pair<Boolean, String> {
        val pin = pin() ?: return false to "The test size and sum for the add-on are not written as size:sha256."
        if (!published(pin)) return false to "The Torrentio add-on is not published yet."
        val dir = dir(ctx)
        if (present(dir, pin)) return true to "The add-on is ready"
        val client = OkHttpClient.Builder()
            .dns(SecureDns.dns)
            .connectTimeout(20, TimeUnit.SECONDS)
            .readTimeout(60, TimeUnit.SECONDS)
            .build()
        val url = baseFor(sysProp("debug.holo.torrentio_base")) + pin.name
        progress(0, pin.size)
        val throttle = Throttle()
        var got = 0L
        return try {
            dir.mkdirs()
            client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
                if (!resp.isSuccessful) return@use false to "The download answered ${resp.code}"
                val ok = install(dir, pin, CountingStream(resp.body.byteStream(), cancel) {}) { n ->
                    got += n
                    if (throttle.due(got, pin.size)) progress(got, pin.size)
                }
                if (ok) {
                    progress(pin.size, pin.size)
                    true to "The add-on is ready"
                } else {
                    false to "The download arrived damaged. Try again"
                }
            }
        } catch (_: AddonCancelled) {
            false to CANCELLED
        } catch (e: Exception) {
            Log.w(TAG, "download failed: ${e.message}")
            false to "The download failed: ${e.message ?: e.javaClass.simpleName}"
        }
    }

    // --- running ---

    private val lock = Any()
    @Volatile private var started: Started? = null
    private var callback: ConnectivityManager.NetworkCallback? = null
    private val tell = Executors.newSingleThreadExecutor { r -> Thread(r, "torrentio-net").apply { isDaemon = true } }
    @Volatile private var lastMetered: Boolean? = null
    private var appCtx: Context? = null

    /** The running add-on's address, without starting it. */
    fun runningBase(): String? = started?.base

    /**
     * Starts the add-on if it is not running (only a downloaded file whose size and sum are right is
     * loaded) and returns its address, or null. The reason a start failed goes to [lastError].
     */
    fun ensureStarted(ctx: Context): String? = synchronized(lock) {
        started?.let { return it.base }
        lastError = null
        val pin = pin()
        if (pin == null || !published(pin) || !present(dir(ctx), pin)) {
            lastError = "Needs Torrentio. Get it in Add-ons."
            return null
        }
        val so = File(dir(ctx), pin.name)
        val data = dataDir(ctx).apply { mkdirs() }
        System.loadLibrary("mangareader")
        val line = nativeStart(so.absolutePath, JSONObject().put("data", data.absolutePath).toString(), ctx.applicationContext)
        val result = parseStart(line)
        val s = result.getOrNull()
        if (s == null) {
            lastError = result.exceptionOrNull()?.message
            Log.w(TAG, "the add-on did not start: $lastError")
            return null
        }
        Log.i(TAG, "start line: port=${s.port} secret=${s.secret.take(4)}... version=${s.version}")
        started = s
        watchNetwork(ctx.applicationContext, TorrentioClient(s.base))
        s.base
    }

    /** Why the last start did not happen, as a sentence for the person. */
    @Volatile var lastError: String? = null
        private set

    /** The phone's own word on it. A test can force "metered" with `setprop debug.holo.torrentio_metered 1`. */
    private fun forced(): Boolean = sysProp("debug.holo.torrentio_metered") == "1"

    private fun isMetered(cm: ConnectivityManager): Boolean = forced() || cm.isActiveNetworkMetered

    /** Tells the add-on at once, and again each time the connection turns metered or unmetered. */
    private fun watchNetwork(ctx: Context, client: TorrentioClient) {
        appCtx = ctx
        val cm = ctx.getSystemService(ConnectivityManager::class.java) ?: return
        val first = isMetered(cm)
        lastMetered = first
        client.network(first).onSuccess { Log.i(TAG, "told the add-on: metered=$first -> $it") }
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                val metered = forced() || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                if (lastMetered == metered) return
                lastMetered = metered
                tell.execute {
                    val answer = client.network(metered)
                    Log.i(TAG, "told the add-on: metered=$metered -> ${answer.getOrElse { "failed: ${it.message}" }}")
                }
            }

            // No connection at all: the next one is told again, whatever it is.
            override fun onLost(network: Network) {
                lastMetered = null
            }
        }
        callback = cb
        try {
            cm.registerDefaultNetworkCallback(cb)
        } catch (e: Exception) {
            Log.w(TAG, "could not watch the connection: ${e.message}")
        }
    }

    /** True while the phone's connection is metered (mobile data). */
    fun metered(ctx: Context): Boolean =
        ctx.getSystemService(ConnectivityManager::class.java)?.let { isMetered(it) } ?: false

    /** The player closed: the add-on pauses its torrents. Does nothing if it is not running. */
    fun playerClosed() {
        val s = started ?: return
        tell.execute { TorrentioClient(s.base).close() }
    }

    /** Stops the add-on and the watching. Safe when it is not running. */
    fun stop() = synchronized(lock) {
        val s = started
        started = null
        lastMetered = null
        val cb = callback
        callback = null
        if (cb != null) {
            try {
                appCtx?.getSystemService(ConnectivityManager::class.java)?.unregisterNetworkCallback(cb)
            } catch (_: Exception) {
            }
        }
        if (s != null) {
            Log.i(TAG, "stopping the add-on")
            nativeStop()
        }
    }

    /** Remove: stops the add-on, then deletes its folder with everything in it. */
    fun delete(ctx: Context) {
        stop()
        dir(ctx).let { d -> d.walkTopDown().forEach { it.setWritable(true) }; d.deleteRecursively() }
    }

    @JvmStatic external fun nativeStart(soPath: String, config: String, context: Any?): String
    @JvmStatic external fun nativeStop()
}
