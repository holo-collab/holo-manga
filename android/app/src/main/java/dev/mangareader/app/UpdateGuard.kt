package dev.mangareader.app

import java.net.ConnectException
import java.net.NoRouteToHostException
import java.net.SocketTimeoutException
import java.net.UnknownHostException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Semaphore
import java.util.concurrent.atomic.AtomicLong

/** The phone has no network at all, so nothing was tried. */
class NoConnectionException : java.io.IOException("No connection to the internet")

/** A site that just failed [UpdateGuard.breakAfter] times in a row: the rest of its titles are not tried for a while. */
class SiteSkippedException(message: String) : java.io.IOException(message)

/** The check was stopped before this title's turn. */
class UpdateStoppedException : java.io.IOException("Stopped")

/**
 * Rules for a library update's requests: at most [perSite] at a time for one site and
 * [overall] in all, [spacingMs] between two starts on one site, a retry with back-off when
 * the connection (not the site's answer) failed, and a pause for a site that keeps failing
 * so 200 titles do not each wait out their own failure.
 */
class UpdateGuard(
    private val perSite: Int = 1,
    private val overall: Int = 6,
    private val spacingMs: Long = 250,
    val breakAfter: Int = 3,
    private val breakForMs: Long = 60_000,
    private val backoffMs: LongArray = longArrayOf(1500, 4000),
    private val now: () -> Long = System::currentTimeMillis,
    private val sleep: (Long) -> Unit = { Thread.sleep(it) },
    private val online: () -> Boolean = { true },
) {
    private val sites = ConcurrentHashMap<Long, Semaphore>()
    private val global = Semaphore(overall, true)
    private val lastStart = ConcurrentHashMap<Long, Long>()
    private val fails = ConcurrentHashMap<Long, Int>()
    private val failedAt = ConcurrentHashMap<Long, Long>()
    private val lastMessage = ConcurrentHashMap<Long, String>()
    private val tickets = AtomicLong(0)
    @Volatile private var stoppedBelow = 0L

    /** Taken when a title is queued; a [stop] after that cancels it. */
    fun ticket(): Long = tickets.incrementAndGet()

    /** Titles queued so far, and not yet started, are dropped. */
    fun stop() {
        stoppedBelow = tickets.get()
        resetBreakers()
    }

    /** Clears per-site circuit breakers when a fresh library update or user retry starts. */
    fun resetBreakers() {
        fails.clear()
        failedAt.clear()
        lastMessage.clear()
    }

    fun <T> run(site: Long, ticket: Long = Long.MAX_VALUE, useBreaker: Boolean = true, task: () -> T): T {
        if (ticket <= stoppedBelow) throw UpdateStoppedException()
        if (useBreaker) openBreaker(site)?.let { throw SiteSkippedException(it) }
        val sem = sites.computeIfAbsent(site) { Semaphore(perSite, true) }
        sem.acquire()
        try {
            global.acquire()
            try {
                if (ticket <= stoppedBelow) throw UpdateStoppedException()
                if (useBreaker) openBreaker(site)?.let { throw SiteSkippedException(it) }
                if (!online()) throw NoConnectionException()
                spaceOut(site)
                return attempt(site, task)
            } finally {
                global.release()
            }
        } finally {
            sem.release()
        }
    }

    private fun openBreaker(site: Long): String? {
        val n = fails[site] ?: 0
        if (n < breakAfter) return null
        if (now() - (failedAt[site] ?: 0L) >= breakForMs) {
            fails.remove(site)
            return null
        }
        return lastMessage[site] ?: "The site could not be reached"
    }

    private fun spaceOut(site: Long) {
        val wait = spacingMs - (now() - (lastStart[site] ?: 0L))
        if (wait > 0) sleep(wait)
        lastStart[site] = now()
    }

    private fun <T> attempt(site: Long, task: () -> T): T {
        var tries = 0
        while (true) {
            try {
                val r = task()
                fails.remove(site)
                return r
            } catch (t: Throwable) {
                if (!isConnectionFailure(t)) {
                    // The site did answer: its connection is fine.
                    fails.remove(site)
                    throw t
                }
                if (tries < backoffMs.size) {
                    sleep(backoffMs[tries++])
                    continue
                }
                fails[site] = (fails[site] ?: 0) + 1
                failedAt[site] = now()
                lastMessage[site] = t.message ?: t.javaClass.simpleName
                throw t
            }
        }
    }

    companion object {
        /** The request never got an answer: the name, the route or the wait failed. */
        fun isConnectionFailure(t: Throwable): Boolean {
            var c: Throwable? = t
            var hops = 0
            while (c != null && hops++ < 8) {
                if (c is UnknownHostException || c is ConnectException || c is NoRouteToHostException || c is SocketTimeoutException) {
                    return true
                }
                c = c.cause
            }
            return false
        }
    }
}
