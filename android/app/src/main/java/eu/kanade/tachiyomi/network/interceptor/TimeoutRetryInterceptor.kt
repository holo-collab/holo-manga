package eu.kanade.tachiyomi.network.interceptor

import okhttp3.Interceptor
import okhttp3.Response
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit

/**
 * Splits long-stalling idempotent GET/HEAD reads (such as Cloudflare/origin TTFB hangs)
 * into bounded retry attempts and evicts stalled pooled connections between tries,
 * instead of blocking a single 30s read until it fails once with SocketTimeoutException.
 */
class TimeoutRetryInterceptor(
    private val evictConnections: () -> Unit = {},
    private val demoteHost: (host: String) -> Boolean = { false },
    private val onRetry: (host: String, attempt: Int, nextTimeoutMs: Int, rotated: Boolean) -> Unit = { _, _, _, _ -> },
    private val attemptTimeoutsMs: IntArray = DEFAULT_ATTEMPT_TIMEOUTS_MS,
) : Interceptor {

    override fun intercept(chain: Interceptor.Chain): Response {
        val request = chain.request()
        val baseReadTimeoutMs = chain.readTimeoutMillis()
        val callTimeout = chain.call().timeout()
        val callTimeoutMs = TimeUnit.NANOSECONDS.toMillis(callTimeout.timeoutNanos()).toInt()
        if (!shouldSplitTimeouts(request.method, baseReadTimeoutMs, callTimeoutMs, attemptTimeoutsMs)) {
            return chain.proceed(request)
        }

        val deadlineNs = if (callTimeout.hasDeadline()) {
            callTimeout.deadlineNanoTime()
        } else {
            System.nanoTime() + TimeUnit.MILLISECONDS.toNanos(callTimeoutMs.toLong())
        }
        var lastError: SocketTimeoutException? = null
        var rotatedLast = false

        for (index in attemptTimeoutsMs.indices) {
            if (chain.call().isCanceled()) {
                throw lastError ?: SocketTimeoutException("canceled")
            }
            val remainingMs = TimeUnit.NANOSECONDS.toMillis(deadlineNs - System.nanoTime())
            if (remainingMs <= 0L) break

            val budgetMs = minOf(
                baseReadTimeoutMs.toLong(),
                attemptTimeoutsMs[index].toLong(),
                remainingMs,
            ).toInt().coerceAtLeast(1)

            if (index > 0) {
                onRetry(request.url.host, index + 1, budgetMs, rotatedLast)
            }

            try {
                return chain.withReadTimeout(budgetMs, TimeUnit.MILLISECONDS).proceed(request)
            } catch (e: SocketTimeoutException) {
                lastError = e
                if (chain.call().isCanceled() || index == attemptTimeoutsMs.lastIndex) {
                    throw e
                }
                evictConnections()
                rotatedLast = demoteHost(request.url.host)
            }
        }

        throw lastError ?: SocketTimeoutException("timeout")
    }

    companion object {
        val DEFAULT_ATTEMPT_TIMEOUTS_MS = intArrayOf(6_000, 8_000, 11_000, 15_000)

        internal fun shouldSplitTimeouts(
            method: String,
            readTimeoutMs: Int,
            callTimeoutMs: Int,
            attemptTimeoutsMs: IntArray,
        ): Boolean {
            if (attemptTimeoutsMs.isEmpty()) return false
            if (method != "GET" && method != "HEAD") return false
            if (callTimeoutMs <= 0) return false
            return readTimeoutMs in 10_001..30_000
        }
    }
}
