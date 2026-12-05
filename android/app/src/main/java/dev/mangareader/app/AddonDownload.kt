package dev.mangareader.app

import java.io.File
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.atomic.AtomicBoolean

/** The person pressed Cancel on an add-on's download. */
class AddonCancelled : IOException("cancelled")

/**
 * Counts the bytes of an add-on's download as they arrive and gives them to [onBytes], and
 * stops with [AddonCancelled] once [cancel] is set. The count is of the bytes really read,
 * so a progress bar built from it moves with the transfer.
 */
class CountingStream(
    input: InputStream,
    private val cancel: AtomicBoolean,
    private val onBytes: (Long) -> Unit,
) : FilterInputStream(input) {
    override fun read(): Int {
        if (cancel.get()) throw AddonCancelled()
        val b = super.read()
        if (b >= 0) onBytes(1)
        return b
    }

    override fun read(buf: ByteArray, off: Int, len: Int): Int {
        if (cancel.get()) throw AddonCancelled()
        val n = super.read(buf, off, len)
        if (n > 0) onBytes(n.toLong())
        return n
    }
}

/** Lets a download report no more than a few times a second, and always the last count. */
class Throttle(private val everyMs: Long = 120) {
    private var last = 0L

    fun due(done: Long, total: Long): Boolean {
        val now = System.nanoTime() / 1_000_000
        val end = total > 0 && done >= total
        if (end || last == 0L || now - last >= everyMs) {
            last = now
            return true
        }
        return false
    }
}

/** What a folder takes, in bytes (0 if it is not there). */
fun dirBytes(dir: File): Long =
    if (!dir.exists()) 0L else dir.walkTopDown().filter { it.isFile }.sumOf { it.length() }
