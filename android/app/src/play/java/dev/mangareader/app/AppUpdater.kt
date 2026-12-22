package dev.mangareader.app

import android.app.Activity
import android.content.Context
import okhttp3.OkHttpClient
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Play Store stub: self-updating via external APKs is disabled in the Google Play build
 * (updates are delivered exclusively through Google Play).
 */
object AppUpdater {
    const val CANCELLED = "cancelled"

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
        data object SessionCommitted : InstallResult()
        data object NeedsPermission : InstallResult()
        data class Error(val message: String) : InstallResult()
    }

    fun canInstall(ctx: Context): Boolean = false
    fun isAllowedUrl(url: String, allowLoopback: Boolean = false): Boolean = false
    fun cleanupParts(cacheDir: File) {}
    fun client(): OkHttpClient = OkHttpClient()

    fun fetchReleaseJson(
        client: OkHttpClient,
        url: String,
        userAgent: String,
        allowLoopback: Boolean = false,
    ): FetchResult = FetchResult.NotFound

    fun downloadAndVerify(
        client: OkHttpClient,
        stageDir: File,
        url: String,
        assetName: String,
        expectedSize: Long,
        expectedSha256: String,
        checksumsUrl: String,
        userAgent: String,
        cancel: AtomicBoolean,
        allowLoopback: Boolean = false,
        onProgress: (Long, Long) -> Unit = { _, _ -> },
    ): DownloadResult = DownloadResult.Error("Updates are managed by Google Play.")

    fun installApk(activity: Activity, apkFile: File): InstallResult =
        InstallResult.Error("Updates are managed by Google Play.")
}
