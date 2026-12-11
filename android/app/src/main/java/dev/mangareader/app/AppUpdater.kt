package dev.mangareader.app

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.FileOutputStream
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

object AppUpdater {
    const val CANCELLED = "cancelled"
    const val MAX_JSON_BYTES = 512L * 1024L
    const val MAX_CHECKSUM_BYTES = 64L * 1024L
    private const val PROGRESS_EVERY_MS = 150L

    sealed class FetchResult {
        data class Body(val json: String) : FetchResult()
        data object NotFound : FetchResult()
        data class Error(val message: String) : FetchResult()
    }

    sealed class DownloadResult {
        data class Saved(val file: File) : DownloadResult()
        data object Cancelled : DownloadResult()
        data class Error(val message: String) : DownloadResult()
    }

    sealed class InstallResult {
        data object Launched : InstallResult()
        data object NeedsPermission : InstallResult()
        data class Error(val message: String) : InstallResult()
    }

    fun client(): OkHttpClient = OkHttpClient.Builder()
        .dns(SecureDns.dns)
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .build()

    fun isAllowedUrl(url: String, allowLoopback: Boolean = false): Boolean {
        val rest = when {
            url.startsWith("https://") -> url.removePrefix("https://")
            allowLoopback && url.startsWith("http://") -> {
                val authority = url.removePrefix("http://").substringBefore('/').substringBefore('?').substringBefore('#')
                val host = authority.substringBefore(':').lowercase()
                return host == "127.0.0.1" || host == "localhost"
            }
            else -> return false
        }
        val authority = rest.substringBefore('/').substringBefore('?').substringBefore('#')
        val host = authority.substringBefore(':').lowercase()
        return host == "github.com" ||
            host == "api.github.com" ||
            host == "objects.githubusercontent.com" ||
            host == "release-assets.githubusercontent.com" ||
            host == "github-releases.githubusercontent.com" ||
            host.endsWith(".githubusercontent.com")
    }

    fun sanitizeFilename(name: String): String? {
        if (name.isBlank() || name.contains('/') || name.contains('\\') || name.contains("..")) {
            return null
        }
        return name
    }

    fun parseSha256For(text: String, filename: String): String? {
        val base = filename.substringAfterLast('/')
        for (rawLine in text.lineSequence()) {
            val line = rawLine.trim()
            if (line.isEmpty() || line.startsWith("#")) continue
            val parts = line.split(Regex("\\s+"), limit = 2)
            if (parts.size != 2) continue
            val hex = parts[0].trim()
            if (hex.length != 64 || !hex.all { it in '0'..'9' || it in 'a'..'f' || it in 'A'..'F' }) {
                continue
            }
            val entryName = parts[1].trim().removePrefix("*").substringAfterLast('/')
            if (entryName == filename || entryName == base) {
                return hex.lowercase()
            }
        }
        return null
    }

    fun cleanupParts(cacheDir: File) {
        val stage = File(cacheDir, "app-update")
        stage.listFiles()?.forEach { f ->
            if (f.name.endsWith(".part")) {
                f.delete()
            }
        }
    }

    fun fetchReleaseJson(
        client: OkHttpClient,
        url: String,
        userAgent: String,
        allowLoopback: Boolean = false,
    ): FetchResult {
        if (!isAllowedUrl(url, allowLoopback)) {
            return FetchResult.Error("Update check address is not allowed")
        }
        return try {
            val req = Request.Builder()
                .url(url)
                .header("User-Agent", userAgent)
                .header("Accept", "application/vnd.github+json")
                .build()
            client.newCall(req).execute().use { resp ->
                if (resp.code == 404) {
                    return FetchResult.NotFound
                }
                if (!resp.isSuccessful) {
                    return FetchResult.Error("Update server returned HTTP ${resp.code}")
                }
                val body = resp.body ?: return FetchResult.Error("Empty update response")
                val bytes = readCapped(body.byteStream(), MAX_JSON_BYTES)
                FetchResult.Body(bytes.toString(Charsets.UTF_8))
            }
        } catch (e: Exception) {
            FetchResult.Error("Couldn't check for updates: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    fun downloadAndVerify(
        client: OkHttpClient,
        dir: File,
        url: String,
        filename: String,
        expectedSize: Long,
        expectedSha256: String,
        checksumsUrl: String,
        userAgent: String,
        cancel: AtomicBoolean,
        allowLoopback: Boolean = false,
        onProgress: (Long, Long) -> Unit,
    ): DownloadResult {
        val cleanName = sanitizeFilename(filename)
            ?: return DownloadResult.Error("Update filename is not valid")
        if (!isAllowedUrl(url, allowLoopback)) {
            return DownloadResult.Error("Download address is not on the update allow-list")
        }
        if (checksumsUrl.isNotEmpty() && !isAllowedUrl(checksumsUrl, allowLoopback)) {
            return DownloadResult.Error("Checksum address is not on the update allow-list")
        }
        if (!dir.exists() && !dir.mkdirs()) {
            return DownloadResult.Error("Couldn't prepare update folder")
        }
        val dest = File(dir, cleanName)
        val part = File(dir, "$cleanName.part")
        if (part.exists()) part.delete()

        return try {
            val req = Request.Builder().url(url).header("User-Agent", userAgent).build()
            val actualHash = client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) {
                    return DownloadResult.Error("Download returned HTTP ${resp.code}")
                }
                val body = resp.body ?: return DownloadResult.Error("Empty download body")
                val contentLength = body.contentLength().coerceAtLeast(0L)
                val total = if (expectedSize > 0L) expectedSize else contentLength

                val digest = MessageDigest.getInstance("SHA-256")
                val buf = ByteArray(64 * 1024)
                var done = 0L
                var lastReportMs = 0L
                onProgress(0L, total)

                FileOutputStream(part).use { out ->
                    body.byteStream().use { input ->
                        while (true) {
                            if (cancel.get()) {
                                throw CancelledException()
                            }
                            val n = input.read(buf)
                            if (n < 0) break
                            if (n > 0) {
                                out.write(buf, 0, n)
                                digest.update(buf, 0, n)
                                done += n.toLong()
                                val now = System.currentTimeMillis()
                                if (now - lastReportMs >= PROGRESS_EVERY_MS) {
                                    lastReportMs = now
                                    onProgress(done, total)
                                }
                            }
                        }
                    }
                    out.flush()
                }
                onProgress(done, maxOf(done, total))
                digest.digest().joinToString("") { "%02x".format(it) }
            }

            val wantedHash = expectedSha256.ifEmpty {
                fetchWantedSha256(client, checksumsUrl, cleanName, userAgent, allowLoopback).orEmpty()
            }
            if (wantedHash.isNotEmpty() && !actualHash.equals(wantedHash, ignoreCase = true)) {
                part.delete()
                return DownloadResult.Error("Downloaded update failed SHA-256 verification")
            }

            if (dest.exists()) dest.delete()
            if (!part.renameTo(dest)) {
                part.delete()
                return DownloadResult.Error("Couldn't finalize downloaded update")
            }
            DownloadResult.Saved(dest)
        } catch (_: CancelledException) {
            part.delete()
            DownloadResult.Cancelled
        } catch (e: Exception) {
            part.delete()
            DownloadResult.Error("Download failed: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    fun installApk(activity: Activity, apkFile: File): InstallResult {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !activity.packageManager.canRequestPackageInstalls()) {
                val permIntent = Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:${activity.packageName}"),
                )
                activity.startActivity(permIntent)
                return InstallResult.NeedsPermission
            }
            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", apkFile)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(intent)
            InstallResult.Launched
        } catch (e: Exception) {
            InstallResult.Error("Couldn't open APK installer: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun fetchWantedSha256(
        client: OkHttpClient,
        checksumsUrl: String,
        filename: String,
        userAgent: String,
        allowLoopback: Boolean,
    ): String? {
        if (checksumsUrl.isEmpty() || !isAllowedUrl(checksumsUrl, allowLoopback)) return null
        return try {
            val req = Request.Builder().url(checksumsUrl).header("User-Agent", userAgent).build()
            client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return null
                val body = resp.body ?: return null
                val text = readCapped(body.byteStream(), MAX_CHECKSUM_BYTES).toString(Charsets.UTF_8)
                parseSha256For(text, filename)
            }
        } catch (_: Exception) {
            null
        }
    }

    private fun readCapped(stream: java.io.InputStream, limit: Long): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val buf = ByteArray(8 * 1024)
        var remaining = limit
        stream.use { s ->
            while (remaining > 0) {
                val toRead = minOf(buf.size.toLong(), remaining).toInt()
                val n = s.read(buf, 0, toRead)
                if (n <= 0) break
                out.write(buf, 0, n)
                remaining -= n.toLong()
            }
        }
        return out.toByteArray()
    }

    private class CancelledException : RuntimeException(CANCELLED)
}
