package dev.mangareader.app

import java.io.File
import java.util.concurrent.atomic.AtomicLong

/**
 * Deterministic disk cache helpers for persistent covers and bounded-LRU + sliding-TTL reader pages.
 * Keeps Android file naming and policy aligned with `manga_core::disk_cache`.
 */
object DiskImageCache {
    const val COVER_PX = 192
    const val PAGE_CACHE_MAX_BYTES = 512L * 1024L * 1024L
    const val PAGE_CACHE_TRIM_BYTES = 435L * 1024L * 1024L
    private const val TRIM_THRESHOLD_BYTES = 16L * 1024L * 1024L
    private const val TOUCH_INTERVAL_MS = 600_000L
    private const val MIN_VALID_IMAGE_BYTES = 64L

    private val policyMaxBytes = AtomicLong(PAGE_CACHE_MAX_BYTES)
    private val policyTtlMs = AtomicLong(30L * 86_400_000L)
    private val bytesWrittenSinceTrim = AtomicLong(0L)

    fun setCachePolicy(poolMb: Int, ttlDays: Int) {
        val maxB = if (poolMb <= 0) 0L else poolMb.toLong() * 1024L * 1024L
        val ttlM = if (ttlDays <= 0) 0L else ttlDays.toLong() * 86_400_000L
        policyMaxBytes.set(maxB)
        policyTtlMs.set(ttlM)
    }

    fun fnv1a64Hex(input: String): String {
        var h = 0xcbf29ce484222325uL
        val prime = 0x100000001b3uL
        for (b in input.toByteArray(Charsets.UTF_8)) {
            h = (h xor (b.toUByte().toULong())) * prime
        }
        return h.toString(16).padStart(16, '0')
    }

    fun coverUrlName(url: String): String = "u_${fnv1a64Hex(url)}"

    fun legacyCoverName(url: String): String = "${url.hashCode().toUInt().toString(16)}_${url.length}"

    fun coverKeyName(coverKey: String): String = "k_${fnv1a64Hex(coverKey)}"

    fun pageCacheName(sourceId: Long, url: String): String = "p_${fnv1a64Hex("$sourceId\n$url")}"

    fun isPng(bytes: ByteArray): Boolean =
        bytes.size >= 8 &&
            bytes[0] == 0x89.toByte() &&
            bytes[1] == 0x50.toByte() &&
            bytes[2] == 0x4E.toByte() &&
            bytes[3] == 0x47.toByte()

    fun readHit(file: File, nowMs: Long = System.currentTimeMillis(), pinned: Boolean = false): ByteArray? {
        if (!file.isFile || file.length() <= MIN_VALID_IMAGE_BYTES) return null
        val ttl = if (pinned) 0L else policyTtlMs.get()
        val age = nowMs - file.lastModified()
        if (ttl > 0L && age >= ttl) {
            runCatching { file.delete() }
            return null
        }
        val bytes = runCatching { file.readBytes() }.getOrNull() ?: return null
        if (bytes.size <= MIN_VALID_IMAGE_BYTES) return null
        if (age >= TOUCH_INTERVAL_MS) {
            runCatching { file.setLastModified(nowMs) }
        }
        return bytes
    }

    fun writeAtomic(file: File, bytes: ByteArray): Boolean {
        return try {
            file.parentFile?.mkdirs()
            val tmp = File(file.parentFile, ".tmp.${file.name}.${System.nanoTime()}")
            tmp.writeBytes(bytes)
            if (!tmp.renameTo(file)) {
                tmp.copyTo(file, overwrite = true)
                tmp.delete()
            }
            true
        } catch (_: Throwable) {
            false
        }
    }

    fun trimPoolThrottled(dirs: List<File>, writtenBytes: Long) {
        val acc = bytesWrittenSinceTrim.addAndGet(writtenBytes.coerceAtLeast(1L))
        if (acc < TRIM_THRESHOLD_BYTES) return
        if (bytesWrittenSinceTrim.compareAndSet(acc, 0L)) {
            trimPool(dirs)
        }
    }

    fun trimPool(dirs: List<File>, nowMs: Long = System.currentTimeMillis()) {
        val maxB = policyMaxBytes.get()
        val ttl = policyTtlMs.get()
        val kept = ArrayList<File>()
        var total = 0L
        for (dir in dirs) {
            val entries = dir.listFiles() ?: continue
            for (f in entries) {
                if (!f.isFile) continue
                if (f.name.startsWith(".tmp.")) {
                    runCatching { f.delete() }
                    continue
                }
                if (ttl > 0L && (nowMs - f.lastModified()) >= ttl) {
                    runCatching { f.delete() }
                    continue
                }
                total += f.length()
                kept.add(f)
            }
        }
        if (maxB <= 0L || total <= maxB) return
        val target = ((maxB / 20L) * 17L).coerceAtLeast(1L)
        kept.sortBy { it.lastModified() }
        for (f in kept) {
            if (total <= target) break
            val len = f.length()
            if (f.delete()) {
                total -= len
            }
        }
    }

    fun trimLruThrottled(
        dir: File,
        writtenBytes: Long,
        maxBytes: Long = PAGE_CACHE_MAX_BYTES,
        targetBytes: Long = PAGE_CACHE_TRIM_BYTES,
    ) {
        val acc = bytesWrittenSinceTrim.addAndGet(writtenBytes.coerceAtLeast(1L))
        if (acc < TRIM_THRESHOLD_BYTES) return
        if (bytesWrittenSinceTrim.compareAndSet(acc, 0L)) {
            val liveMax = policyMaxBytes.get()
            if (maxBytes == PAGE_CACHE_MAX_BYTES && targetBytes == PAGE_CACHE_TRIM_BYTES) {
                trimPool(listOf(dir))
            } else {
                trimLru(dir, if (liveMax > 0L) liveMax else maxBytes, targetBytes)
            }
        }
    }

    fun trimLru(
        dir: File,
        maxBytes: Long = PAGE_CACHE_MAX_BYTES,
        targetBytes: Long = PAGE_CACHE_TRIM_BYTES,
    ) {
        val files = dir.listFiles()?.filter { it.isFile && !it.name.startsWith(".tmp.") } ?: return
        var total = 0L
        for (f in files) total += f.length()
        if (total <= maxBytes) return
        val ordered = files.sortedBy { it.lastModified() }
        for (f in ordered) {
            if (total <= targetBytes) break
            val len = f.length()
            if (f.delete()) {
                total -= len
            }
        }
    }
}
