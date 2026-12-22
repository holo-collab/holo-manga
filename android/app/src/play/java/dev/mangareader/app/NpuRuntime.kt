package dev.mangareader.app

import android.content.Context
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Play Store stub: runtime download of external native Qualcomm QNN `.so` binaries is disabled
 * in the Google Play build (uses bundled LiteRT CPU/GPU acceleration instead).
 */
object NpuRuntime {
    const val CANCELLED = "cancelled"

    data class ChipInfo(
        val isQualcomm: Boolean,
        val socModel: String,
        val hexVer: String?,
        val label: String,
    )

    fun detectChip(): ChipInfo = ChipInfo(false, "", null, "Bundled GPU/CPU")
    fun npuDir(ctx: Context): File = File(ctx.filesDir, "npu/disabled")
    fun cacheDir(ctx: Context): File = File(ctx.cacheDir, "npu-cache").apply { mkdirs() }
    fun isInstalled(ctx: Context): Boolean = false
    fun diskBytes(ctx: Context): Long = 0L
    fun statusSummary(ctx: Context): String = "Using bundled graphics acceleration"
    fun delete(ctx: Context) {
        File(ctx.filesDir, "npu").deleteRecursively()
        File(ctx.cacheDir, "npu-cache").deleteRecursively()
    }

    fun installFromMaven(
        ctx: Context,
        cancel: AtomicBoolean,
        onProgress: (Long, Long) -> Unit = { _, _ -> },
    ): Pair<Boolean, String> = false to "Using bundled graphics acceleration."
}
