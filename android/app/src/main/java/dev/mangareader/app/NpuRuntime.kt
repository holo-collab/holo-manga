package dev.mangareader.app

import android.content.Context
import android.os.Build
import android.util.Log
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.zip.ZipInputStream

/**
 * Qualcomm Snapdragon Hexagon HTP NPU detection & on-demand chip-exact QNN 2.51.0 installer.
 *
 * Instead of bloating the APK with +90 MB of every Hexagon Skel (V68..V81), Holo Manga detects the
 * device's Snapdragon chip (e.g., SM8850 -> V81) and extracts only the 5 matching QNN `.so` files
 * directly from Maven Central into `filesDir/npu/arm64-v8a/`.
 *
 * Qualcomm's LiteRT delegate (`libQnnTFLiteDelegate.so`) comes the same way rather than inside
 * the APK: it is not open source, so the app itself ships none of Qualcomm's code.
 */
object NpuRuntime {
    private const val TAG = "HoloMangaNpu"
    private const val QNN_AAR_URL =
        "https://repo1.maven.org/maven2/com/qualcomm/qti/qnn-runtime/2.51.0/qnn-runtime-2.51.0.aar"
    private const val DELEGATE_AAR_URL =
        "https://repo1.maven.org/maven2/com/qualcomm/qti/qnn-litert-delegate/2.51.0/qnn-litert-delegate-2.51.0.aar"

    /** Each archive to download, and the files to take out of it, for Hexagon [hex]. */
    fun downloads(hex: String): Map<String, Set<String>> = mapOf(
        QNN_AAR_URL to setOf(
            "jni/arm64-v8a/libQnnHtp.so",
            "jni/arm64-v8a/libQnnSystem.so",
            "jni/arm64-v8a/libQnnHtpPrepare.so",
            "jni/arm64-v8a/libQnnHtp${hex}Stub.so",
            "jni/arm64-v8a/libQnnHtp${hex}Skel.so",
        ),
        DELEGATE_AAR_URL to setOf("jni/arm64-v8a/libQnnTFLiteDelegate.so"),
    )

    /** Everything the NPU needs for Hexagon [hex] is in [dir]. */
    fun isComplete(dir: File, hex: String): Boolean =
        listOf("libQnnHtp.so", "libQnnSystem.so", "libQnnHtpPrepare.so", "libQnnHtp${hex}Stub.so", "libQnnHtp${hex}Skel.so", "libQnnTFLiteDelegate.so")
            .all { File(dir, it).isFile }

    data class ChipInfo(
        val isQualcomm: Boolean,
        val socModel: String,
        val hexVer: String?,
        val label: String,
    )

    fun detectChip(): ChipInfo {
        val mfg = if (Build.VERSION.SDK_INT >= 31) (Build.SOC_MANUFACTURER ?: "") else ""
        val soc = if (Build.VERSION.SDK_INT >= 31) (Build.SOC_MODEL ?: "").uppercase() else ""
        val isQcom = mfg.equals("QTI", ignoreCase = true) ||
            mfg.contains("Qualcomm", ignoreCase = true) ||
            soc.startsWith("SM") || soc.startsWith("QCS") || soc.startsWith("SD")

        var hex = when {
            soc.startsWith("SM8850") -> "V81"
            soc.startsWith("SM8750") || soc.startsWith("SM8735") -> "V79"
            soc.startsWith("SM8650") || soc.startsWith("SM8635") -> "V75"
            soc.startsWith("SM8550") -> "V73"
            soc.startsWith("SM8450") || soc.startsWith("SM8475") -> "V69"
            soc.startsWith("SM8350") -> "V68"
            else -> null
        }
        // Fallback: inspect vendor DSP stub names on Qualcomm devices (e.g. libSnpeHtpV81Stub.so)
        if (hex == null && isQcom) {
            val vendorLibs = File("/vendor/lib64").list() ?: emptyArray()
            for (v in listOf("V81", "V79", "V75", "V73", "V69", "V68")) {
                if (vendorLibs.any { it.contains("Htp$v", ignoreCase = true) }) {
                    hex = v
                    break
                }
            }
        }
        val label = when {
            !isQcom -> listOf(mfg, soc).filter { it.isNotBlank() }.joinToString(" ").ifEmpty { "Non-Qualcomm CPU" }
            soc == "SM8850" -> "Snapdragon 8 Elite Gen 5 (Hexagon $hex)"
            soc == "SM8750" -> "Snapdragon 8 Elite (Hexagon $hex)"
            soc == "SM8650" -> "Snapdragon 8 Gen 3 (Hexagon $hex)"
            soc == "SM8550" -> "Snapdragon 8 Gen 2 (Hexagon $hex)"
            hex != null -> "Qualcomm $soc (Hexagon $hex)"
            else -> "Qualcomm $soc (CPU mode)"
        }
        return ChipInfo(isQcom && hex != null, soc, hex, label)
    }

    fun npuDir(ctx: Context): File = File(ctx.filesDir, "npu/arm64-v8a").apply { mkdirs() }

    fun cacheDir(ctx: Context): File = File(ctx.filesDir, "npu/cache").apply { mkdirs() }

    fun isInstalled(ctx: Context): Boolean {
        val chip = detectChip()
        val hex = chip.hexVer ?: return false
        return isComplete(npuDir(ctx), hex)
    }

    fun statusSummary(ctx: Context): String {
        val chip = detectChip()
        return when {
            !chip.isQualcomm -> "${chip.label} · using the graphics chip"
            isInstalled(ctx) -> "${chip.label} · AI chip ready"
            else -> "Optional, faster: tap INSTALL to download Qualcomm's AI chip files. Uses the graphics chip until then"
        }
    }

    /** The message of an install that was stopped by Cancel. */
    const val CANCELLED = "cancelled"

    /** Takes the AI chip files off the phone (and the compiled models made from them). */
    fun delete(ctx: Context) {
        npuDir(ctx).deleteRecursively()
        cacheDir(ctx).deleteRecursively()
    }

    /** What really went wrong with an install, in words a person can act on (details are in the log). */
    fun failureWords(t: Throwable): String {
        val msg = t.message.orEmpty()
        return when {
            msg.contains("ENOSPC") || msg.contains("No space left", ignoreCase = true) -> "there isn't enough room on the phone"
            t is java.net.UnknownHostException -> "there is no connection to the internet"
            t is java.net.SocketTimeoutException -> "the connection took too long"
            t is java.util.zip.ZipException -> "the download was damaged"
            t is java.io.IOException -> "the connection broke off"
            msg.startsWith("the server answered") -> msg
            else -> "something went wrong while saving the files"
        }
    }

    /** What the installed files and what was compiled from them take, in bytes. */
    fun diskBytes(ctx: Context): Long = dirBytes(File(ctx.filesDir, "npu"))

    /**
     * Downloads both archives and keeps the chip's files. [onBytes] hears the bytes that have
     * arrived and the total of the two archives (0 if it could not be asked); [cancel] stops it.
     */
    fun installFromMaven(ctx: Context, cancel: AtomicBoolean, onBytes: (Long, Long) -> Unit): Pair<Boolean, String> {
        val chip = detectChip()
        val hex = chip.hexVer
            ?: return false to "This phone's AI chip (${chip.label}) isn't supported; its main processor is used instead"
        val outDir = npuDir(ctx)
        val tmpDir = File(ctx.filesDir, "npu/tmp_${hex}").apply {
            deleteRecursively()
            mkdirs()
        }
        return try {
            val client = OkHttpClient.Builder()
                .dns(SecureDns.dns)
                .connectTimeout(20, TimeUnit.SECONDS)
                .readTimeout(120, TimeUnit.SECONDS)
                .build()
            // The two archives' sizes, asked first so the bar knows the whole.
            val total = downloads(hex).keys.sumOf { url ->
                try {
                    client.newCall(Request.Builder().url(url).head().build()).execute().use { it.header("Content-Length")?.toLongOrNull() ?: 0L }
                } catch (_: Exception) {
                    0L
                }
            }
            var got = 0L
            val throttle = Throttle()
            onBytes(0, total)
            val extracted = HashSet<String>()
            for ((url, wanted) in downloads(hex)) client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
                if (!resp.isSuccessful) throw RuntimeException("the server answered ${resp.code}")
                val body = CountingStream(resp.body.byteStream(), cancel) { n ->
                    got += n
                    if (throttle.due(got, total)) onBytes(got, total)
                }
                ZipInputStream(body.buffered(64 * 1024)).use { zis ->
                    var entry = zis.nextEntry
                    while (entry != null) {
                        if (entry.name in wanted) {
                            val name = entry.name.substringAfterLast('/')
                            val dst = File(tmpDir, name)
                            dst.outputStream().use { out -> zis.copyTo(out, 64 * 1024) }
                            dst.setReadable(true, false)
                            dst.setExecutable(true, false)
                            extracted.add(name)
                        }
                        zis.closeEntry()
                        entry = zis.nextEntry
                    }
                }
            }
            if (!extracted.contains("libQnnHtp.so") || !extracted.contains("libQnnHtp${hex}Skel.so") || !extracted.contains("libQnnTFLiteDelegate.so")) {
                tmpDir.deleteRecursively()
                return false to "Missing Hexagon $hex binaries in QNN archive"
            }
            tmpDir.listFiles()?.forEach { f ->
                val target = File(outDir, f.name)
                if (target.exists()) target.delete()
                if (!f.renameTo(target)) {
                    f.copyTo(target, overwrite = true)
                    f.delete()
                }
                target.setReadable(true, false)
                target.setExecutable(true, false)
            }
            tmpDir.deleteRecursively()
            Log.i(TAG, "Installed QNN NPU ($hex) libs: $extracted")
            onBytes(total, total)
            true to "Qualcomm Hexagon $hex NPU ready!"
        } catch (t: Throwable) {
            tmpDir.deleteRecursively()
            if (t is AddonCancelled || cancel.get()) return false to CANCELLED
            Log.e(TAG, "installFromMaven failed", t)
            false to failureWords(t)
        }
    }
}
