package dev.mangareader.app

import java.util.concurrent.Executor
import java.util.concurrent.ExecutionException
import java.util.concurrent.Executors
import java.util.concurrent.FutureTask
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException

/**
 * One start at a time with a time limit, and no lock held while it runs. A caller that waits longer
 * than [limitMs] gets an error it can show; a start that is still going then answers later callers at
 * once with the same error (they do not queue behind it), and if it finishes after all its result is
 * simply there for the next call.
 */
class StartGate<T : Any>(private val limitMs: Long, private val pool: Executor) {
    companion object {
        const val TOO_SLOW = "The add-on is slow to start. Try again in a moment."
    }

    private val lock = Any()
    private var value: T? = null
    private var running: FutureTask<Result<T>>? = null
    private var gaveUp = false

    /** What has started, if anything. Never waits. */
    fun current(): T? = synchronized(lock) { value }

    /** Forgets what has started (it is being stopped) and gives it back. */
    fun clear(): T? = synchronized(lock) { value.also { value = null } }

    /** The started value, or starts it with [work] (on the pool) and waits for it at most [limitMs]. */
    fun get(work: () -> Result<T>): Result<T> {
        val task: FutureTask<Result<T>>
        synchronized(lock) {
            value?.let { return Result.success(it) }
            val r = running
            if (r != null && !r.isDone) {
                if (gaveUp) return Result.failure(IllegalStateException(TOO_SLOW))
                task = r
            } else {
                gaveUp = false
                task = FutureTask {
                    work().also { res -> res.getOrNull()?.let { v -> synchronized(lock) { value = v } } }
                }
                running = task
                pool.execute(task)
            }
        }
        return try {
            task.get(limitMs, TimeUnit.MILLISECONDS)
        } catch (_: TimeoutException) {
            synchronized(lock) { gaveUp = true }
            Result.failure(IllegalStateException(TOO_SLOW))
        } catch (e: ExecutionException) {
            Result.failure(e.cause ?: e)
        }
    }
}

object Limits {
    /** Runs [work] on a thread of its own and waits at most [limitMs]. True when it finished in time. */
    fun runWithin(limitMs: Long, work: () -> Unit): Boolean {
        val task = FutureTask { work() }
        Thread(task, "limited-work").apply { isDaemon = true }.start()
        return try {
            task.get(limitMs, TimeUnit.MILLISECONDS)
            true
        } catch (_: TimeoutException) {
            false
        } catch (_: ExecutionException) {
            true
        }
    }
}

/** The add-on calls the player waits on, and the player's close, which has a place of its own. */
class TorrentioCalls {
    private fun one(name: String) = Executors.newSingleThreadExecutor { r -> Thread(r, name).apply { isDaemon = true } }
    private val calls = one("torrentio-calls")
    private val closer = one("torrentio-close")

    /** Stats and settings: one after the other. */
    fun run(work: () -> Unit) = calls.execute(work)

    /** The player closed: never behind a stats call that has hung. */
    fun close(work: () -> Unit) = closer.execute(work)
}
