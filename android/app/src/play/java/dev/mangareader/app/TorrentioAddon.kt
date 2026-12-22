package dev.mangareader.app

import android.content.Context
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Play Store stub: optional Torrentio add-on is not included in the Google Play build.
 */
object TorrentioAddon {
    const val CANCELLED = "cancelled"
    @Volatile var loadedThisRun: Boolean = false

    fun debuggable(ctx: Context): Boolean =
        (ctx.applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) != 0

    fun diskBytes(ctx: Context): Long = 0L
    fun isIntact(ctx: Context): Boolean = false
    fun stop() {}
    fun stopInBackground() {}
    fun playerClosed() {}
    fun delete(ctx: Context) {}

    fun download(
        ctx: Context,
        source: String,
        keys: String,
        cancel: AtomicBoolean,
        onProgress: (Long, Long) -> Unit,
        update: Boolean = false,
        onKey: (String, String) -> Unit = { _, _ -> },
    ): Pair<Boolean, String> = false to "Unavailable in Google Play build."

    fun checkUpdate(ctx: Context, source: String, keys: String, mobileData: Boolean): String? = null
}
