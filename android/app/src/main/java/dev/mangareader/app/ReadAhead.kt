package dev.mangareader.app

import java.io.File
import java.io.IOException

/**
 * Fetches the pieces of one stream ahead of the player, [parallel] at a time, into [dir],
 * from the piece the player last asked for to the end. The player's own requests are
 * answered from there: a piece already on disk at once, a piece being fetched when it
 * lands, any other piece next (the read-ahead moves to it).
 *
 * The connections the player uses are these same [parallel]: the relay never fetches a
 * piece itself while a read-ahead runs, so the site never sees more than [parallel].
 * After any failure only one fetch runs at a time for the rest of the stream, since
 * "too many requests" is the usual cause.
 */
class ReadAhead(
    private val dir: File,
    private val count: Int,
    private val fetch: (Int) -> ByteArray,
    private val parallel: Int = 2,
    private val backoffMs: Long = 3_000,
    private val tries: Int = 3,
    /** Called each time everything from the player's spot to the end is on disk. */
    private val onCaughtUp: (stored: Int) -> Unit = {},
) {
    private val lock = Object()
    private val have = HashSet<Int>()
    private val inFlight = HashSet<Int>()
    private val attempts = HashMap<Int, Int>()
    private val errors = HashMap<Int, Exception>()
    private var cursor = 0
    private var allowed = parallel
    private var started = false
    private var closed = false

    init {
        dir.mkdirs()
        dir.listFiles()?.forEach { f ->
            if (f.name.endsWith(".ts")) f.name.removeSuffix(".ts").toIntOrNull()?.let { if (it in 0 until count) have += it }
            else f.delete() // a piece cut off half-written
        }
    }

    private fun file(i: Int) = File(dir, "$i.ts")

    /** The player wants piece [i]; waits for it up to [timeoutMs]. */
    fun get(i: Int, timeoutMs: Long = 60_000): ByteArray {
        require(i in 0 until count) { "piece $i of $count" }
        synchronized(lock) {
            if (!started) {
                started = true
                repeat(parallel) { k -> Thread({ work(k) }, "holo-readahead").apply { isDaemon = true }.start() }
            }
            val end = System.currentTimeMillis() + timeoutMs
            while (i !in have) {
                if (closed) throw IOException("stream closed")
                if ((attempts[i] ?: 0) >= tries) {
                    attempts.remove(i)
                    val e = errors.remove(i) ?: IOException("piece $i failed")
                    throw e as? IOException ?: IOException(e.message, e)
                }
                if (i !in inFlight && cursor != i) {
                    cursor = i
                    lock.notifyAll()
                }
                val left = end - System.currentTimeMillis()
                if (left <= 0) throw IOException("timed out after $timeoutMs ms waiting for piece $i")
                lock.wait(left)
            }
        }
        return file(i).readBytes()
    }

    fun close() = synchronized(lock) {
        closed = true
        lock.notifyAll()
    }

    /** The next piece worth fetching, from the cursor on; null when there is none. */
    private fun pick(): Int? {
        for (j in cursor until count) {
            if (j !in have && j !in inFlight && (attempts[j] ?: 0) < tries) return j
        }
        return null
    }

    private fun work(k: Int) {
        while (true) {
            val i = synchronized(lock) {
                var next: Int? = null
                while (!closed) {
                    next = if (k < allowed) pick() else null
                    if (next != null) break
                    lock.wait()
                }
                if (closed) return
                inFlight += next!!
                next
            }
            try {
                val data = fetch(i)
                val part = File(dir, "$i.part")
                part.writeBytes(data)
                if (!part.renameTo(file(i))) throw IOException("could not store piece $i")
                val caughtUp = synchronized(lock) {
                    have += i
                    attempts.remove(i)
                    errors.remove(i)
                    if (inFlight.size == 1 && pick() == null) have.size else -1
                }
                if (caughtUp >= 0) onCaughtUp(caughtUp)
            } catch (e: Exception) {
                synchronized(lock) {
                    attempts[i] = (attempts[i] ?: 0) + 1
                    errors[i] = e
                    allowed = 1
                }
                try { Thread.sleep(backoffMs) } catch (_: InterruptedException) {}
            } finally {
                synchronized(lock) {
                    inFlight -= i
                    lock.notifyAll()
                }
            }
        }
    }
}
