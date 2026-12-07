package dev.mangareader.app

import android.content.Context
import android.util.Log
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.InputStream
import java.security.MessageDigest
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * The optional translation pack: the models that find and read the text on a
 * page. Downloaded from the project's Hugging Face repository on request, each
 * file checked against the size and SHA-256 sum below before it is kept.
 */
object TranslatePack {
    private const val TAG = "HoloMangaTranslate"
    const val BASE = "https://huggingface.co/sebekblessing/holo-manga-translate/resolve/v1/"

    data class PackFile(val name: String, val size: Long, val sha256: String)

    /** Needed whatever the language. */
    val CORE = listOf(
        PackFile("sorter.tflite", 43242136, "bde718968fd2b9d0f684ad3b0e04eb2f67c1e382b0e3d4504f9b7cb763300d4e"),
        PackFile("tracer.tflite", 57307380, "5802a8a08dad0b53c68ce6e7687a4fa493eadc5a9c3a368dd25812d46dc9d0b9"),
    )

    private val ZH = listOf(
        PackFile("reader-zh.tflite", 21151728, "931774ce0c8d1063629edbd087a528d83844da9a8736ad17cd764bb0b8f8b3d0"),
        PackFile("zh.dict.txt", 74947, "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d"),
    )

    /** Each language's reader and its character list. */
    val LANGS = linkedMapOf(
        "ja" to listOf(
            PackFile("reader-ja.tflite", 21151728, "96eb3d44bc3bbee4a7d219c14b5dfd91842f40442b934499f2dd2a051c7bd300"),
            PackFile("ja.dict.txt", 74947, "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d"),
        ),
        "ko" to listOf(
            PackFile("reader-ko.tflite", 13393392, "21d0b14418b958221a44aee931a54ee8c7addd79b6889ebf213853c7346ab8dc"),
            PackFile("ko.dict.txt", 47451, "a88071c68c01707489baa79ebe0405b7beb5cca229f4fc94cc3ef992328802d7"),
        ),
        "zh" to ZH,
        // PP-OCRv6 small reads Latin letters (English, Indonesian...) as well as Chinese.
        "latin" to ZH,
    )

    val FILES: List<PackFile> = (CORE + LANGS.values.flatten()).distinctBy { it.name }

    fun dir(ctx: Context): File = File(ctx.filesDir, "translate")

    /** The files the languages in [langs] need, core first. Unknown codes are skipped. */
    fun filesFor(langs: Set<String>): List<PackFile> = (CORE + LANGS.filterKeys { it in langs }.values.flatten()).distinctBy { it.name }

    /** The languages whose files are all present, with the core files. Only looks; sums are checked on download. */
    fun installed(dir: File): Set<String> {
        if (!CORE.all { File(dir, it.name).isFile }) return emptySet()
        return LANGS.filterValues { fs -> fs.all { File(dir, it.name).isFile } }.keys
    }

    private fun hex(b: ByteArray) = b.joinToString("") { "%02x".format(it) }

    /** The file is there with the right size and sum. */
    fun isIntact(dir: File, f: PackFile): Boolean {
        val file = File(dir, f.name)
        if (!file.isFile || file.length() != f.size) return false
        val md = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buf = ByteArray(64 * 1024)
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                md.update(buf, 0, n)
            }
        }
        return hex(md.digest()) == f.sha256
    }

    /**
     * Writes [bytes] to `<name>.part`, then keeps it as `<name>` only if its size
     * and sum match. On a mismatch both the part and any older copy are removed.
     */
    fun install(dir: File, f: PackFile, bytes: InputStream, onBytes: (Long) -> Unit = {}): Boolean {
        dir.mkdirs()
        val part = File(dir, f.name + ".part")
        val target = File(dir, f.name)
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
                    // More than the pinned size is wrong whatever the sum: stop, keep nothing.
                    if (size > f.size) break
                }
            }
        } catch (t: Throwable) {
            part.delete()
            throw t
        }
        if (size > f.size || size != f.size || hex(md.digest()) != f.sha256) {
            part.delete()
            target.delete()
            return false
        }
        target.delete()
        if (!part.renameTo(target)) {
            part.delete()
            return false
        }
        return true
    }

    /** Files fetched at once. */
    private const val PARALLEL = 4

    private fun mb(bytes: Long) = (bytes + 500_000) / 1_000_000

    /**
     * Fetches [files] [parallel] at a time. [fetch] gets each file and a counter
     * for the bytes as they arrive, and returns null when the file is in place, or
     * what went wrong. [status] hears "Downloading the translation pack: X of Y MB"
     * a few times a second. The first failure is the answer; files still on their
     * way finish, and are kept for next time if they arrived whole.
     */
    /** The message of a download that was stopped by Cancel. */
    const val CANCELLED = "cancelled"

    /**
     * [progress] also hears the bytes that have arrived and the total, a few times a second,
     * and [cancel] stops the download (files still arriving are dropped).
     */
    fun fetchAll(
        files: List<PackFile>,
        parallel: Int,
        status: (String) -> Unit,
        cancel: AtomicBoolean = AtomicBoolean(false),
        progress: ((Long, Long) -> Unit)? = null,
        fetch: (PackFile, (Long) -> Unit) -> String?,
    ): Pair<Boolean, String> {
        val total = files.sumOf { it.size }
        val got = AtomicLong(0)
        val lastSaid = AtomicLong(0)
        val failed = AtomicReference<String?>(null)
        fun say(force: Boolean) {
            val now = System.nanoTime()
            val last = lastSaid.get()
            if (force || (now - last > 120_000_000L && lastSaid.compareAndSet(last, now))) {
                status("Downloading the translation pack: ${mb(got.get())} of ${mb(total)} MB")
                progress?.invoke(got.get(), total)
            }
        }
        val pool = Executors.newFixedThreadPool(parallel.coerceIn(1, files.size.coerceAtLeast(1)))
        try {
            val jobs = files.map { f ->
                pool.submit {
                    if (failed.get() != null || cancel.get()) return@submit
                    val why = try {
                        fetch(f) { n -> got.addAndGet(n); say(false) }
                    } catch (t: Throwable) {
                        Log.e(TAG, "translation pack: ${f.name}", t)
                        "${f.name}: ${t.message ?: t.javaClass.simpleName}"
                    }
                    if (why != null) failed.compareAndSet(null, why)
                }
            }
            jobs.forEach { it.get() }
        } finally {
            pool.shutdown()
        }
        if (cancel.get()) return false to CANCELLED
        failed.get()?.let { return false to "Translation pack download failed: $it" }
        say(true)
        return true to "The translation pack is ready"
    }

    /** Downloads what [langs] need and is not already intact, several files at once. Returns (ok, message for the user). */
    fun download(
        ctx: Context,
        langs: Set<String>,
        cancel: AtomicBoolean = AtomicBoolean(false),
        progress: ((Long, Long) -> Unit)? = null,
        status: (String) -> Unit,
    ): Pair<Boolean, String> {
        val dir = dir(ctx)
        val client = OkHttpClient.Builder()
            .dns(SecureDns.dns)
            .connectTimeout(20, TimeUnit.SECONDS)
            .readTimeout(120, TimeUnit.SECONDS)
            .build()
        val needed = filesFor(langs).filterNot { isIntact(dir, it) }
        status("Downloading the translation pack...")
        progress?.invoke(0, needed.sumOf { it.size })
        val result = fetchAll(needed, PARALLEL, status, cancel, progress) { f, onBytes ->
            client.newCall(Request.Builder().url(BASE + f.name).build()).execute().use { resp ->
                when {
                    !resp.isSuccessful -> "${f.name} answered ${resp.code}"
                    // The counting stream only watches for Cancel here; the bytes are counted by install.
                    !install(dir, f, CountingStream(resp.body.byteStream(), cancel) {}, onBytes) -> "${f.name} arrived damaged. Try again"
                    else -> null
                }
            }
        }
        if (result.first) Log.i(TAG, "translation pack ready for $langs (${needed.size} files fetched)")
        return result
    }

    fun delete(ctx: Context) {
        dir(ctx).deleteRecursively()
    }

    /** What the pack's files take, in bytes. */
    fun diskBytes(ctx: Context): Long = dirBytes(dir(ctx))

    /** Every file the pack can have, for the Add-ons page: `name,bytes,lang|lang;...`. */
    fun spec(): String {
        val parts = CORE.map { "${it.name},${it.size}," } +
            FILES.filter { f -> CORE.none { it.name == f.name } }.map { f ->
                "${f.name},${f.size},${LANGS.filterValues { fs -> fs.any { it.name == f.name } }.keys.joinToString("|")}"
            }
        return parts.joinToString(";")
    }
}
