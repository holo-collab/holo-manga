package dev.mangareader.app

import android.app.Activity
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.provider.Settings
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

object AppUpdater {
    const val CANCELLED = "cancelled"
    const val MAX_JSON_BYTES = 512L * 1024L
    const val MAX_CHECKSUM_BYTES = 64L * 1024L
    const val ACTION_INSTALL_RESULT = "dev.mangareader.app.ACTION_APP_UPDATE_INSTALL_RESULT"
    const val EXTRA_APK_PATH = "dev.mangareader.app.EXTRA_APK_PATH"
    private const val PROGRESS_EVERY_MS = 150L
    private const val MAX_ATTEMPTS = 3
    private const val PREFS_NAME = "holo_app_update"
    private const val KEY_RELAUNCH_MS = "relaunch_after_update_ms"
    const val RELAUNCH_WINDOW_MS = 5L * 60L * 1000L

    fun canInstall(ctx: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O || ctx.packageManager.canRequestPackageInstalls()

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
        /** Session was written & committed; [AppUpdateInstallReceiver] delivers final status. */
        data object SessionCommitted : InstallResult()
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
        val now = System.currentTimeMillis()
        stage.listFiles()?.forEach { f ->
            if (f.name.endsWith(".part") || (now - f.lastModified() > 3600_000L)) {
                f.delete()
            }
        }
    }

    fun cleanupAll(cacheDir: File) {
        val stage = File(cacheDir, "app-update")
        stage.listFiles()?.forEach { it.delete() }
    }

    fun markPendingRelaunch(context: Context) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putLong(KEY_RELAUNCH_MS, System.currentTimeMillis())
            .apply()
    }

    fun clearPendingRelaunch(context: Context) {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .remove(KEY_RELAUNCH_MS)
            .apply()
    }

    fun consumePendingRelaunch(context: Context): Boolean {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val ts = prefs.getLong(KEY_RELAUNCH_MS, 0L)
        if (ts <= 0L) return false
        prefs.edit().remove(KEY_RELAUNCH_MS).apply()
        val age = System.currentTimeMillis() - ts
        return age in 0L..RELAUNCH_WINDOW_MS
    }

    fun failureMessageForStatus(status: Int, rawMessage: String?): String = when (status) {
        PackageInstaller.STATUS_FAILURE_CONFLICT ->
            "Update signature does not match the installed app"
        PackageInstaller.STATUS_FAILURE_STORAGE ->
            "Not enough storage space to install the update"
        PackageInstaller.STATUS_FAILURE_INCOMPATIBLE ->
            "This update is not compatible with this device"
        PackageInstaller.STATUS_FAILURE_INVALID ->
            "Downloaded update package is invalid"
        PackageInstaller.STATUS_FAILURE_BLOCKED ->
            "Installation was blocked by the system"
        else -> {
            val detail = rawMessage?.trim().orEmpty()
            if (detail.isNotEmpty()) "Install failed: $detail" else "Couldn't install the update"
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
            val buf = ByteArray(64 * 1024)
            var done = 0L
            var total = expectedSize
            var lastReportMs = 0L
            onProgress(0L, total)

            for (attempt in 0 until MAX_ATTEMPTS) {
                if (cancel.get()) throw CancelledException()
                val reqBuilder = Request.Builder().url(url).header("User-Agent", userAgent)
                if (done > 0L) {
                    reqBuilder.header("Range", "bytes=$done-")
                }
                var retryableError: String? = null
                try {
                    client.newCall(reqBuilder.build()).execute().use { resp ->
                        val resumed = done > 0L && resp.code == 206
                        if (!resumed && !resp.isSuccessful) {
                            part.delete()
                            return DownloadResult.Error("Download returned HTTP ${resp.code}")
                        }
                        val body = resp.body ?: run {
                            part.delete()
                            return DownloadResult.Error("Empty download body")
                        }
                        val contentLength = body.contentLength().coerceAtLeast(0L)
                        if (!resumed) {
                            done = 0L
                            if (expectedSize <= 0L && contentLength > 0L) {
                                total = contentLength
                            }
                        } else if (expectedSize <= 0L && contentLength > 0L) {
                            total = done + contentLength
                        }

                        FileOutputStream(part, resumed).use { out ->
                            body.byteStream().use { input ->
                                while (true) {
                                    if (cancel.get()) throw CancelledException()
                                    val n = input.read(buf)
                                    if (n < 0) break
                                    if (n > 0) {
                                        out.write(buf, 0, n)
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
                    }
                } catch (e: CancelledException) {
                    throw e
                } catch (e: Exception) {
                    retryableError = "Download failed: ${e.message ?: e.javaClass.simpleName}"
                }

                if (retryableError != null) {
                    if (attempt + 1 < MAX_ATTEMPTS) {
                        Thread.sleep(400L * (attempt + 1))
                        continue
                    }
                    part.delete()
                    return DownloadResult.Error(retryableError)
                }

                if (expectedSize > 0L && done != expectedSize) {
                    if (attempt + 1 < MAX_ATTEMPTS) {
                        Thread.sleep(400L * (attempt + 1))
                        continue
                    }
                    part.delete()
                    return DownloadResult.Error("Downloaded update was incomplete ($done of $expectedSize bytes)")
                }
                break
            }

            onProgress(done, maxOf(done, total))
            val actualHash = sha256File(part)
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

    /**
     * Installs [apkFile] via Android's [PackageInstaller.Session] API:
     * - On Android 12+ (API 31+), requests `USER_ACTION_NOT_REQUIRED` so subsequent self-updates
     *   proceed with zero extra prompts once install permission is granted.
     * - On older Android or first-time updates, [AppUpdateInstallReceiver] receives
     *   `STATUS_PENDING_USER_ACTION` and opens the single system confirmation prompt, reporting
     *   cancellation or exact install failure reasons back to the UI.
     */
    fun installApk(activity: Activity, apkFile: File): InstallResult {
        if (!apkFile.isFile) {
            return InstallResult.Error("Downloaded update file is missing")
        }
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !activity.packageManager.canRequestPackageInstalls()) {
                val permIntent = Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:${activity.packageName}"),
                )
                activity.startActivity(permIntent)
                return InstallResult.NeedsPermission
            }

            val installer = activity.packageManager.packageInstaller
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                setAppPackageName(activity.packageName)
                setSize(apkFile.length())
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    setPackageSource(PackageInstaller.PACKAGE_SOURCE_LOCAL_FILE)
                }
            }

            val sessionId = installer.createSession(params)
            val session = installer.openSession(sessionId)
            try {
                FileInputStream(apkFile).use { input ->
                    session.openWrite("holo-manga-update.apk", 0L, apkFile.length()).use { out ->
                        val buf = ByteArray(64 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            if (n > 0) out.write(buf, 0, n)
                        }
                        session.fsync(out)
                    }
                }

                markPendingRelaunch(activity)
                val callbackIntent = Intent(ACTION_INSTALL_RESULT).apply {
                    component = ComponentName(activity, AppUpdateInstallReceiver::class.java)
                    putExtra(EXTRA_APK_PATH, apkFile.absolutePath)
                }
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                val pending = PendingIntent.getBroadcast(activity, sessionId, callbackIntent, flags)
                session.commit(pending.intentSender)
                InstallResult.SessionCommitted
            } catch (e: Exception) {
                clearPendingRelaunch(activity)
                try { session.abandon() } catch (_: Exception) {}
                throw e
            } finally {
                try { session.close() } catch (_: Exception) {}
            }
        } catch (e: Exception) {
            InstallResult.Error("Couldn't start update install: ${e.message ?: e.javaClass.simpleName}")
        }
    }

    private fun sha256File(file: File): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(64 * 1024)
        FileInputStream(file).use { input ->
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                if (n > 0) digest.update(buf, 0, n)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }

    private fun fetchWantedSha256(
        client: OkHttpClient,
        checksumsUrl: String,
        filename: String,
        userAgent: String,
        allowLoopback: Boolean,
    ): String? {
        if (checksumsUrl.isEmpty() || !isAllowedUrl(checksumsUrl, allowLoopback)) return null
        for (attempt in 0..1) {
            try {
                val req = Request.Builder().url(checksumsUrl).header("User-Agent", userAgent).build()
                client.newCall(req).execute().use { resp ->
                    if (resp.isSuccessful) {
                        val body = resp.body
                        if (body != null) {
                            val text = readCapped(body.byteStream(), MAX_CHECKSUM_BYTES).toString(Charsets.UTF_8)
                            parseSha256For(text, filename)?.let { return it }
                        }
                    }
                }
            } catch (_: Exception) {
            }
            if (attempt == 0) {
                try { Thread.sleep(250L) } catch (_: InterruptedException) {}
            }
        }
        return null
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
