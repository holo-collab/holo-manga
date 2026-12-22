package dev.mangareader.app

import android.content.Context
import android.content.pm.ApplicationInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.Log
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.security.MessageDigest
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

    // OLD PINS, TEMPORARY: until the add-on's public release carries addon.json, the built-in page
    // falls back to BASE and FILE below. When that release exists, delete BASE, FILE, the markers
    // around FILE, checkTorrentioRelease in app/build.gradle.kts, and downloadOld.
    const val BASE = "https://github.com/holo-collab/holo-torrentio/releases/download/v0.1.0/"

    // RELEASE VALUES BEGIN: the only place; a release build refuses to be made while the sum is the placeholder
    // (see checkTorrentioRelease in app/build.gradle.kts).
    val FILE = TranslatePack.PackFile("libholo_torrentio-android-arm64.so", 11590280L, "550d81891d9da330bab541b81b151a971de052687d5bfe24a39c7e6ae7129730")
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

    /** The tester's address for the list, key, signature and file (`setprop debug.holo.torrentio_base`), only in a debuggable build; null when none. */
    fun testBase(debuggable: Boolean, read: (String) -> String?): String? = testProp(debuggable, "debug.holo.torrentio_base", read)?.trim()?.ifEmpty { null }

    /** Where a file of the page is read from: its latest release, or the tester's address when there is one. */
    fun urlFor(source: String, name: String, testBase: String?): String =
        if (testBase.isNullOrBlank()) releaseUrl(source, name) else baseFor(testBase) + name

    /** The version its list gave for the installed file; empty when none was kept (installed before versions were kept, or the old way). */
    fun installedVersion(dir: File): String = try {
        JSONObject(File(dir, RECORD).readText()).optString("version", "")
    } catch (_: Exception) {
        ""
    }

    /** A test hook's value: heard only in a debuggable build (a shipped app never reads the phone's properties). */
    fun testProp(debuggable: Boolean, name: String, read: (String) -> String?): String? = if (debuggable) read(name) else null

    /** The pin the app checks against, given whether it is a debuggable build and how a property is read. */
    fun pinWith(debuggable: Boolean, read: (String) -> String?): TranslatePack.PackFile? =
        pinFor(FILE, testProp(debuggable, "debug.holo.torrentio_pin", read))

    /** The address downloads come from, with the same rule. */
    fun baseWith(debuggable: Boolean, read: (String) -> String?): String =
        baseFor(testProp(debuggable, "debug.holo.torrentio_base", read))

    /** A debug property of the phone (the test hooks), or null. */
    private fun sysProp(name: String): String? = try {
        val p = Runtime.getRuntime().exec(arrayOf("getprop", name))
        val s = p.inputStream.bufferedReader().readText().trim()
        p.waitFor(2, TimeUnit.SECONDS)
        s.ifEmpty { null }
    } catch (_: Exception) {
        null
    }

    /** The app is a debuggable build (only then are the test properties heard). */
    fun debuggable(ctx: Context): Boolean = ctx.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0

    /** What the installed file is checked against: its list's size and sum (see [writeRecord]), else the old pins. */
    private fun pin(ctx: Context): TranslatePack.PackFile? = pinWith(debuggable(ctx), ::sysProp)?.let { installedPin(dir(ctx), it) }

    private const val RECORD = "installed.json"

    /** The size and sum its list gave for the installed file, or [base] when it was not installed from a list. */
    fun installedPin(dir: File, base: TranslatePack.PackFile): TranslatePack.PackFile {
        return try {
            val o = JSONObject(File(dir, RECORD).readText())
            val size = o.getLong("size")
            val sum = o.getString("sha256")
            if (size > 0 && Regex("[0-9a-f]{64}").matches(sum)) base.copy(size = size, sha256 = sum) else base
        } catch (_: Exception) {
            base
        }
    }

    fun writeRecord(dir: File, pin: TranslatePack.PackFile, version: String, source: String) {
        File(dir, RECORD).writeText(JSONObject().put("size", pin.size).put("sha256", pin.sha256).put("version", version).put("source", source).toString())
    }

    /** The page's latest release file, for a source written "owner/repo". */
    fun releaseUrl(source: String, name: String): String = "https://github.com/$source/releases/latest/download/$name"

    const val LIST_LIMIT = 64L * 1024
    private const val KEY_LIMIT = 4096L

    /** A small file's answer: code 0 got it, 1 not found, 2 failed (the bytes are the sentence). */
    class Small(val code: Int, val bytes: ByteArray)

    fun fetchSmall(client: OkHttpClient, url: String, limit: Long): Small = try {
        client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
            when {
                resp.code == 404 -> Small(1, ByteArray(0))
                !resp.isSuccessful -> Small(2, "The page answered ${resp.code}".toByteArray())
                else -> {
                    val body = readUpTo(resp.body.byteStream(), limit.toInt() + 1)
                    if (body.size > limit) Small(2, "The file on that page is too big.".toByteArray()) else Small(0, body)
                }
            }
        }
    } catch (e: Exception) {
        Small(2, "Couldn't reach the page: ${e.message ?: e.javaClass.simpleName}".toByteArray())
    }

    private fun readUpTo(stream: java.io.InputStream, maxBytes: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val buf = ByteArray(8192)
        var total = 0
        while (total < maxBytes) {
            val n = stream.read(buf, 0, minOf(buf.size, maxBytes - total))
            if (n <= 0) break
            out.write(buf, 0, n)
            total += n
        }
        return out.toByteArray()
    }

    /** The shared decision (core's addon_source::plan_json): what to download from the page, or why not. */
    @JvmStatic external fun nativeAddonPlan(source: String, keys: String, listCode: Int, list: ByteArray, sigCode: Int, sig: ByteArray, pubCode: Int, pub: ByteArray): String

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

    /**
     * Like [install] for an update: the new file is written beside the old one and replaces it only when
     * its size and sum are right; [beforeSwap] runs just before. A file that is wrong, or a download that
     * stops, leaves the old file, its record and the add-on's data exactly as they were.
     */
    fun installReplacing(dir: File, pin: TranslatePack.PackFile, bytes: InputStream, onBytes: (Long) -> Unit, beforeSwap: () -> Unit): Boolean {
        dir.mkdirs()
        val part = File(dir, pin.name + ".part")
        val target = File(dir, pin.name)
        val md = MessageDigest.getInstance("SHA-256")
        var size = 0L
        try {
            part.outputStream().use { out ->
                val buf = ByteArray(64 * 1024)
                while (true) {
                    val n = bytes.read(buf)
                    if (n < 0) break
                    md.update(buf, 0, n)
                    out.write(buf, 0, n)
                    size += n
                    onBytes(n.toLong())
                    if (size > pin.size) break
                }
            }
        } catch (t: Throwable) {
            part.delete()
            throw t
        }
        val sum = md.digest().joinToString("") { "%02x".format(it) }
        if (size != pin.size || sum != pin.sha256) {
            part.delete()
            return false
        }
        beforeSwap()
        target.setWritable(true)
        if (!part.renameTo(target)) {
            part.delete()
            return false
        }
        target.setReadOnly()
        return true
    }

    /** The file is there with the right size and sum. */
    fun present(dir: File, pin: TranslatePack.PackFile): Boolean = TranslatePack.isIntact(dir, pin)

    /** The file is downloaded and whole (what the Add-ons row calls "here"). */
    fun isIntact(ctx: Context): Boolean {
        val pin = pin(ctx) ?: return false
        return published(pin) && present(dir(ctx), pin)
    }

    /** What the add-on takes on this phone: its file and everything it keeps. */
    fun diskBytes(ctx: Context): Long = dirBytes(dir(ctx))

    const val CANCELLED = "cancelled"

    /**
     * Downloads the add-on from the page [source] ("owner/repo", given by the app's core): reads the page's
     * list, then the file for this phone, and keeps it only if its size and sum are the list's. [keys] is what
     * the app remembers of each page's key; [learn] hears a page's key the first time.
     */
    fun download(ctx: Context, source: String, keys: String, cancel: AtomicBoolean, progress: (Long, Long) -> Unit, update: Boolean = false, learn: (String, String) -> Unit): Pair<Boolean, String> {
        val client = OkHttpClient.Builder().dns(SecureDns.dns).connectTimeout(20, TimeUnit.SECONDS).readTimeout(60, TimeUnit.SECONDS).build()
        val base = testBase(debuggable(ctx), ::sysProp)
        return downloadFrom(
            dir(ctx), source, keys, cancel, progress, learn,
            urlOf = { src, name -> urlFor(src, name, base) },
            small = { url, limit -> fetchSmall(client, url, limit) },
            plan = ::nativeAddonPlan,
            open = { url ->
                val resp = client.newCall(Request.Builder().url(url).build()).execute()
                if (resp.isSuccessful) resp.body.byteStream().let { st -> object : InputStream() {
                    override fun read() = st.read()
                    override fun read(b: ByteArray, o: Int, l: Int) = st.read(b, o, l)
                    override fun close() { st.close(); resp.close() }
                } } else { val c = resp.code; resp.close(); throw java.io.IOException("The download answered $c") }
            },
            old = if (update) ({ false to "The page has no add-on list." }) else ({ downloadOld(ctx, cancel, progress) }),
            // An update stops the running add-on just before the new program takes the old one's place.
            beforeSwap = if (update) ({ stop() }) else null,
        )
    }

    /** The shared check (core's addon_source::check_json): `{"update":"<version>"}`, `{}`, or `{"error":..}`. */
    @JvmStatic external fun nativeAddonCheck(source: String, keys: String, listCode: Int, list: ByteArray, sigCode: Int, sig: ByteArray, pubCode: Int, pub: ByteArray, version: String, size: Long, sha256: String): String

    /**
     * Is there a later add-on on the page? Reads the list like a download does and asks the shared check. Null when no
     * check was made (the phone is on mobile data and the add-on's "Use mobile data" is off).
     */
    fun checkUpdate(ctx: Context, source: String, keys: String, mobileData: Boolean): String? {
        if (!mobileData && metered(ctx)) return null
        val pin = pin(ctx) ?: return "{}"
        val client = OkHttpClient.Builder().dns(SecureDns.dns).connectTimeout(20, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).build()
        val base = testBase(debuggable(ctx), ::sysProp)
        val list = fetchSmall(client, urlFor(source, "addon.json", base), LIST_LIMIT)
        val ok = list.code == 0
        val sig = if (ok) fetchSmall(client, urlFor(source, "addon.json.sig", base), KEY_LIMIT) else Small(1, ByteArray(0))
        val pub = if (ok) fetchSmall(client, urlFor(source, "addon.pub", base), KEY_LIMIT) else Small(1, ByteArray(0))
        return try {
            nativeAddonCheck(source, keys, list.code, list.bytes, sig.code, sig.bytes, pub.code, pub.bytes, installedVersion(dir(ctx)), pin.size, pin.sha256)
        } catch (_: Exception) {
            "{}"
        }
    }

    /** True once the add-on's program was loaded in this run of the app (a new file then needs the app restarted). */
    @Volatile var loadedThisRun = false
        private set

    /** The steps of [download] with the network and the shared decision handed in (so a test can stand in for them). */
    fun downloadFrom(
        dir: File,
        source: String,
        keys: String,
        cancel: AtomicBoolean,
        progress: (Long, Long) -> Unit,
        learn: (String, String) -> Unit,
        small: (String, Long) -> Small,
        plan: (String, String, Int, ByteArray, Int, ByteArray, Int, ByteArray) -> String,
        open: (String) -> InputStream,
        old: () -> Pair<Boolean, String>,
        urlOf: (String, String) -> String = ::releaseUrl,
        beforeSwap: (() -> Unit)? = null,
    ): Pair<Boolean, String> {
        val list = small(urlOf(source, "addon.json"), LIST_LIMIT)
        val ok = list.code == 0
        val sig = if (ok) small(urlOf(source, "addon.json.sig"), KEY_LIMIT) else Small(1, ByteArray(0))
        val pub = if (ok) small(urlOf(source, "addon.pub"), KEY_LIMIT) else Small(1, ByteArray(0))
        val answer = try {
            JSONObject(plan(source, keys, list.code, list.bytes, sig.code, sig.bytes, pub.code, pub.bytes))
        } catch (_: Exception) {
            return false to "The add-on list could not be checked."
        }
        if (answer.has("error")) return false to answer.getString("error")
        if (answer.optString("mode") == "old") return old()
        val pin = TranslatePack.PackFile(FILE.name, answer.getLong("size"), answer.getString("sha256"))
        if (!answer.isNull("learn")) learn(source, answer.getString("learn"))
        dir.mkdirs()
        progress(0, pin.size)
        val throttle = Throttle()
        var got = 0L
        return try {
            val stream = open(urlOf(source, answer.getString("name")))
            stream.use { raw ->
                val count = { n: Long ->
                    got += n
                    if (throttle.due(got, pin.size)) progress(got, pin.size)
                }
                // An update keeps the old program until the new one is whole (and stops it just before the swap).
                val ok2 = if (beforeSwap == null) install(dir, pin, CountingStream(raw, cancel) {}, count) else installReplacing(dir, pin, CountingStream(raw, cancel) {}, count, beforeSwap)
                if (ok2) {
                    writeRecord(dir, pin, answer.optString("version"), source)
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

    /** The old way: the pinned file of the old release. TEMPORARY, see OLD PINS above. */
    private fun downloadOld(ctx: Context, cancel: AtomicBoolean, progress: (Long, Long) -> Unit): Pair<Boolean, String> {
        File(dir(ctx), RECORD).delete()
        val pin = pinWith(debuggable(ctx), ::sysProp) ?: return false to "The test size and sum for the add-on are not written as size:sha256."
        if (!published(pin)) return false to "The add-on is not published yet."
        val dir = dir(ctx)
        if (present(dir, pin)) return true to "The add-on is ready"
        val client = OkHttpClient.Builder()
            .dns(SecureDns.dns)
            .connectTimeout(20, TimeUnit.SECONDS)
            .readTimeout(60, TimeUnit.SECONDS)
            .build()
        val url = baseWith(debuggable(ctx), ::sysProp) + pin.name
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

    /** How long a start may take before the caller is told, as on the desktop. */
    const val START_LIMIT_MS = 10_000L

    /** How long a stop is waited for before it is left to finish on its own. */
    const val STOP_LIMIT_MS = 3_000L

    private val startPool = Executors.newCachedThreadPool { r -> Thread(r, "torrentio-start").apply { isDaemon = true } }
    private val gate = StartGate<Started>(START_LIMIT_MS, startPool)
    private val lock = Any()
    private var callback: ConnectivityManager.NetworkCallback? = null
    private val tell = Executors.newSingleThreadExecutor { r -> Thread(r, "torrentio-net").apply { isDaemon = true } }
    private val closer = Executors.newSingleThreadExecutor { r -> Thread(r, "torrentio-close").apply { isDaemon = true } }
    @Volatile private var lastMetered: Boolean? = null
    @Volatile private var debugBuild = false
    private var appCtx: Context? = null

    /** The running add-on's address, without starting it. */
    fun runningBase(): String? = gate.current()?.base

    /**
     * Starts the add-on if it is not running (only a downloaded file whose size and sum are right is
     * loaded) and returns its address, or null. The reason a start failed goes to [lastError]. No lock is
     * held while it starts, and a start that does not answer in [START_LIMIT_MS] is an error here.
     */
    fun ensureStarted(ctx: Context): String? {
        gate.current()?.let { return it.base }
        lastError = null
        val result = gate.get { startNow(ctx) }
        val s = result.getOrNull()
        if (s == null) lastError = result.exceptionOrNull()?.message
        return s?.base
    }

    private fun startNow(ctx: Context): Result<Started> {
        val pin = pin(ctx)
        if (pin == null || !published(pin) || !present(dir(ctx), pin)) {
            return Result.failure(IllegalStateException("Needs Torrentio. Get it in Add-ons."))
        }
        val so = File(dir(ctx), pin.name)
        val data = dataDir(ctx).apply { mkdirs() }
        System.loadLibrary("mangareader")
        val line = nativeStart(so.absolutePath, JSONObject().put("data", data.absolutePath).toString(), ctx.applicationContext)
        val result = parseStart(line)
        val s = result.getOrNull()
        if (s == null) {
            Log.w(TAG, "the add-on did not start: ${result.exceptionOrNull()?.message}")
            return result
        }
        Log.i(TAG, "start line: ${LogSafe.started(s.port, s.version)}")
        debugBuild = debuggable(ctx)
        loadedThisRun = true
        watchNetwork(ctx.applicationContext, TorrentioClient(s.base))
        return result
    }

    /** Why the last start did not happen, as a sentence for the person. */
    @Volatile var lastError: String? = null
        private set

    /** The phone's own word on it. A debuggable build can force "metered" with `setprop debug.holo.torrentio_metered 1`. */
    private fun forced(): Boolean = debugBuild && testProp(true, "debug.holo.torrentio_metered", ::sysProp) == "1"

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
        val s = gate.current() ?: return
        closer.execute { TorrentioClient(s.base).close() }
    }

    /**
     * Stops the add-on and the watching. Safe when it is not running. What it takes is quick; the add-on's
     * own stop is waited for at most [STOP_LIMIT_MS] and then left to finish by itself.
     */
    fun stop() {
        val s = gate.clear()
        lastMetered = null
        val cb: ConnectivityManager.NetworkCallback?
        synchronized(lock) {
            cb = callback
            callback = null
        }
        if (cb != null) {
            try {
                appCtx?.getSystemService(ConnectivityManager::class.java)?.unregisterNetworkCallback(cb)
            } catch (_: Exception) {
            }
        }
        if (s != null) {
            Log.i(TAG, "stopping the add-on")
            if (!Limits.runWithin(STOP_LIMIT_MS) { nativeStop() }) Log.w(TAG, "the add-on did not stop in time; it is left to finish")
        }
    }

    /** For a window that is closing: the stop goes to a worker and nobody waits for it. */
    fun stopInBackground() {
        Thread({ stop() }, "torrentio-stop").apply { isDaemon = true }.start()
    }

    /** Remove: stops the add-on, then deletes its folder with everything in it. */
    fun delete(ctx: Context) {
        stop()
        dir(ctx).let { d -> d.walkTopDown().forEach { it.setWritable(true) }; d.deleteRecursively() }
    }

    @JvmStatic external fun nativeStart(soPath: String, config: String, context: Any?): String
    @JvmStatic external fun nativeStop()
}
