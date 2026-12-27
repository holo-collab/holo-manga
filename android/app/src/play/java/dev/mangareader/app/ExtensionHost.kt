package dev.mangareader.app

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.util.Log
import eu.kanade.tachiyomi.network.NetworkHelper
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer

/**
 * Google Play Store ExtensionHost: provides shared OkHttp networking, cover/page disk cache,
 * cookie-jar cleanup, and local/SAF page reading without any APK/DEX classloading or package
 * enumeration. User-added extensions in the Play build run strictly inside Rust's sandboxed
 * QuickJS engine (`holo-ext-js`).
 */
class ExtensionHost(private val context: Context) {
    companion object {
        @Volatile var current: ExtensionHost? = null
        private const val TAG = "HoloMangaPlayHost"
        const val UPDATES_PER_SOURCE = 1
        const val UPDATES_OVERALL = 6
    }

    private val network: NetworkHelper get() = Injekt.get()
    private val guard = UpdateGuard()

    fun httpClient(): OkHttpClient = network.client
    fun jsHttpClient(): OkHttpClient = network.jsClient
    fun sourceObject(sourceId: Long): Any? = null
    fun ensureLoaded() {}
    fun preferencesOf(sourceId: Long, name: String): android.content.SharedPreferences? = null
    fun sourceName(sourceId: Long): String = "Extension settings"
    fun openSourceSettings(ctx: Context, sourceId: Long) {}

    fun reloadExtensions(): String = "[]"
    fun ensureLoadedJson(): String = "[]"
    fun installedVersionsJson(): String = "{}"
    fun installedChanged(): Boolean = false
    fun installedVersionOf(pkgName: String): Long? = null
    fun notLoadedWhy(pkgName: String): String = "Not installed"

    fun updateTicket(): Long = guard.ticket()
    fun stopUpdates() = guard.stop()
    fun resetUpdateBreakers() = guard.resetBreakers()

    fun fetchSourceFeed(sourceId: Long, feedKind: Int, query: String, page: Int, filtersJson: String = "[]"): Triple<String, Boolean, String> =
        Triple("[]", false, "Source not found")
    fun sourceFilters(sourceId: Long): String = "[]"
    fun markMangaDetailsRequested(sourceId: Long, url: String) {}
    fun fetchMangaDetails(sourceId: Long, url: String, title: String = ""): Pair<String, String> =
        Pair("{}", "Source not found")
    fun fetchChapters(sourceId: Long, url: String, title: String = "", ticket: Long = -1L, background: Boolean = false): Pair<String, String> =
        Pair("[]", "Source not found")
    fun fetchPageList(sourceId: Long, chapterUrl: String): Pair<String, String> =
        Pair("[]", "Source not found")
    fun fetchPageImageRgba(
        sourceId: Long,
        pageIndex: Int,
        pageUrl: String,
        imageUrl: String,
        onProgress: ((Int) -> Unit)? = null,
        onError: ((String) -> Unit)? = null,
    ): Triple<Int, Int, ByteArray>? {
        onError?.invoke("Source not found")
        return null
    }

    /** Reads local `file://` / SAF `content://` / HTTP page bytes for Save & Crop in the reader. */
    fun fetchPageImageBytes(sourceId: Long, pageIndex: Int, pageUrl: String, imageUrl: String): Pair<ByteArray?, String> {
        return try {
            val target = imageUrl.ifBlank { pageUrl }
            when {
                target.startsWith("file://") -> {
                    val f = File(Uri.parse(target).path ?: target.removePrefix("file://"))
                    if (f.isFile) Pair(f.readBytes(), "") else Pair(null, "File not found")
                }
                target.startsWith("content://") -> {
                    val bytes = context.contentResolver.openInputStream(Uri.parse(target))?.use { it.readBytes() }
                    if (bytes != null) Pair(bytes, "") else Pair(null, "Couldn't read file")
                }
                target.startsWith("http://") || target.startsWith("https://") -> {
                    network.client.newCall(Request.Builder().url(target).build()).execute().use { resp ->
                        if (resp.isSuccessful) Pair(resp.body.bytes(), "") else Pair(null, "HTTP ${resp.code}")
                    }
                }
                else -> Pair(null, "Unsupported page address")
            }
        } catch (t: Throwable) {
            Pair(null, t.message ?: "Couldn't read page")
        }
    }

    fun fetchVideos(sourceId: Long, episodeUrl: String, tag: String = ""): Pair<String, String> =
        Pair("[]", "Source not found")
    fun loadHoster(token: String): Pair<String, String> = Pair("[]", "Server not found")
    fun resolveVideo(token: String): Pair<String, String> = Pair("{}", "Source not found")

    fun downloadChapter(
        sourceId: Long,
        mangaId: Long,
        chapterId: Long,
        chapterUrl: String,
        cancelled: () -> Boolean,
        onProgress: (Int, Int) -> Unit,
    ): Pair<String, String> = Pair("", "Source not found")

    fun fetchText(url: String): String? = try {
        network.client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
            if (resp.isSuccessful) resp.body.string() else null
        }
    } catch (_: Throwable) {
        null
    }

    fun fetchRepoIndex(repoUrl: String): Pair<String, String> = Pair("[]", "Use a JS extension list URL")
    fun installPrivateExtension(apkUrl: String, pkgName: String): Pair<Boolean, String> =
        Pair(false, "APK extensions are unavailable in the Google Play build")
    fun removePrivateExtension(pkgName: String): Pair<Boolean, String> = Pair(true, "")

    private fun coverPersistentDir(): File = File(context.filesDir, "covers").apply { mkdirs() }
    private fun coverCacheDir(): File = File(context.cacheDir, "covers").apply { mkdirs() }
    private fun pageCacheDir(): File = File(context.cacheDir, "pages").apply { mkdirs() }
    fun downloadsRoot(): File = File(context.filesDir, "downloads").apply { mkdirs() }

    fun clearAllDownloads() {
        downloadsRoot().listFiles()?.forEach { it.deleteRecursively() }
    }

    fun clearCoverCache() {
        coverCacheDir().listFiles()?.forEach { it.delete() }
        coverPersistentDir().listFiles()?.forEach { it.delete() }
        pageCacheDir().listFiles()?.forEach { it.delete() }
    }

    fun trimCachePool() {
        DiskImageCache.trimPool(listOf(pageCacheDir(), coverCacheDir()))
    }

    fun clearCloudflareClearance(url: String) {
        val httpUrl = url.toHttpUrlOrNull() ?: return
        runCatching {
            network.cookieJar.remove(httpUrl, listOf("cf_clearance"))
            android.webkit.CookieManager.getInstance().flush()
        }
    }

    fun fetchCoverRgba(sourceId: Long, coverKey: String, coverUrl: String, prefetchOnly: Boolean = false): Triple<Int, Int, ByteArray>? {
        if (coverUrl.isBlank()) return null
        val isBanner = coverKey.startsWith("meta_banw:")
        val persistent = coverKey.startsWith("cov:")
        val primaryDir = if (persistent) coverPersistentDir() else coverCacheDir()
        val cacheUrl = if (isBanner) "banw:$coverUrl" else coverUrl
        val urlName = DiskImageCache.coverUrlName(cacheUrl)
        val file = File(primaryDir, urlName)
        val legacyDirFile = File(coverCacheDir(), urlName)
        val oldHashFile = if (isBanner) null else File(coverCacheDir(), DiskImageCache.legacyCoverName(coverUrl))
        val keyFile = if (persistent) File(coverPersistentDir(), DiskImageCache.coverKeyName(coverKey)) else null
        if (prefetchOnly && ((file.isFile && file.length() > 0L) || (keyFile != null && keyFile.isFile && keyFile.length() > 0L))) {
            return Triple(1, 1, ByteArray(0))
        }
        return try {
            val targetAspect = if (isBanner) 3.0f else (1f / 1.48f)
            val primaryHit = DiskImageCache.readHit(file, pinned = persistent)
            val legacyHit = if (primaryHit == null) {
                (if (persistent) DiskImageCache.readHit(legacyDirFile, pinned = true) else null)
                    ?: oldHashFile?.let { DiskImageCache.readHit(it, pinned = persistent) }
            } else {
                null
            }
            val lanHit = if (primaryHit == null && legacyHit == null) {
                MainActivity.fetchLanCacheCover(cacheUrl, coverKey)
            } else {
                null
            }
            val cached = primaryHit ?: legacyHit ?: lanHit
            if (cached != null) {
                val decoded = decodeAndCacheCover192(
                    cached,
                    file,
                    keyFile,
                    fresh = legacyHit != null || lanHit != null,
                    targetAspect = targetAspect,
                )
                if (decoded != null) {
                    if (legacyHit == null && keyFile != null && !keyFile.isFile) {
                        DiskImageCache.writeAtomic(keyFile, cached)
                    }
                    return decoded
                }
            }

            val downloaded = if (coverUrl.startsWith("http")) {
                runCatching {
                    network.client.newCall(Request.Builder().url(coverUrl).build()).execute().use { resp ->
                        if (resp.isSuccessful) resp.body.bytes() else null
                    }
                }.getOrNull()
            } else {
                null
            }
            if (downloaded != null) {
                val decoded = decodeAndCacheCover192(downloaded, file, keyFile, fresh = true, targetAspect = targetAspect)
                if (decoded != null) {
                    runCatching { file.takeIf { it.isFile }?.readBytes() }
                        .getOrNull()
                        ?.let { MainActivity.putCloudCacheCover(cacheUrl, it) }
                    return decoded
                }
            }
            val lateLan = MainActivity.fetchLanCacheCover(cacheUrl, coverKey)
            if (lateLan != null) {
                val decoded = decodeAndCacheCover192(lateLan, file, keyFile, fresh = true, targetAspect = targetAspect)
                if (decoded != null) {
                    if (!persistent) {
                        DiskImageCache.trimPoolThrottled(listOf(pageCacheDir(), coverCacheDir()), lateLan.size.toLong())
                    }
                    return decoded
                }
            }
            val fallback = keyFile?.let { DiskImageCache.readHit(it) } ?: return null
            decodeAndCacheCover192(fallback, file, null, fresh = false, targetAspect = targetAspect)
        } catch (t: Throwable) {
            Log.w(TAG, "fetchCoverRgba failed ($coverUrl): ${t.message}")
            null
        }
    }

    @Suppress("DEPRECATION")
    private fun webpLossyFormat(): Bitmap.CompressFormat =
        if (Build.VERSION.SDK_INT >= 30) Bitmap.CompressFormat.WEBP_LOSSY else Bitmap.CompressFormat.WEBP

    private fun decodeAndCacheCover192(
        bytes: ByteArray,
        file: File,
        keyFile: File?,
        fresh: Boolean,
        targetAspect: Float = 1f / 1.48f,
    ): Triple<Int, Int, ByteArray>? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val rawW = bounds.outWidth
        val rawH = bounds.outHeight
        if (rawW <= 0 || rawH <= 0) return null
        val targetPx = DiskImageCache.COVER_PX
        var sample = 1
        while (rawW / (sample * 2) >= targetPx && rawH / (sample * 2) >= targetPx) sample *= 2
        val opts = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return null
        val outBmp = if (decoded.width == targetPx && decoded.height == targetPx) {
            if (decoded.config == Bitmap.Config.ARGB_8888) decoded else decoded.copy(Bitmap.Config.ARGB_8888, false).also { decoded.recycle() }
        } else {
            val srcAspect = decoded.width.toFloat() / decoded.height.toFloat()
            val (cropW, cropH) = if (srcAspect > targetAspect) {
                (decoded.height * targetAspect) to decoded.height.toFloat()
            } else {
                decoded.width.toFloat() to (decoded.width / targetAspect)
            }
            val ox = ((decoded.width - cropW) * 0.5f).toInt().coerceIn(0, decoded.width - 1)
            val oy = ((decoded.height - cropH) * 0.5f).toInt().coerceIn(0, decoded.height - 1)
            val cw = cropW.toInt().coerceIn(1, decoded.width - ox)
            val ch = cropH.toInt().coerceIn(1, decoded.height - oy)
            val fitted = Bitmap.createBitmap(targetPx, targetPx, Bitmap.Config.ARGB_8888)
            Canvas(fitted).drawBitmap(
                decoded,
                Rect(ox, oy, ox + cw, oy + ch),
                Rect(0, 0, targetPx, targetPx),
                Paint(Paint.FILTER_BITMAP_FLAG),
            )
            decoded.recycle()
            fitted
        }
        return try {
            if (fresh || rawW != targetPx || rawH != targetPx) {
                val baos = ByteArrayOutputStream()
                if (outBmp.compress(webpLossyFormat(), 85, baos) && baos.size() > 64) {
                    val encoded = baos.toByteArray()
                    DiskImageCache.writeAtomic(file, encoded)
                    if (keyFile != null) DiskImageCache.writeAtomic(keyFile, encoded)
                }
            }
            val buf = ByteBuffer.allocate(targetPx * targetPx * 4)
            outBmp.copyPixelsToBuffer(buf)
            Triple(targetPx, targetPx, buf.array())
        } finally {
            outBmp.recycle()
        }
    }
}
