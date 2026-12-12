package eu.kanade.tachiyomi.network.interceptor

import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.ServerSocket
import java.net.SocketTimeoutException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

class TimeoutRetryInterceptorTest {
    @Test
    fun `shouldSplitTimeouts only targets bounded idempotent GET and HEAD`() {
        val schedule = intArrayOf(150, 250)
        assertTrue(TimeoutRetryInterceptor.shouldSplitTimeouts("GET", 30_000, 120_000, schedule))
        assertTrue(TimeoutRetryInterceptor.shouldSplitTimeouts("HEAD", 15_000, 45_000, schedule))
        assertFalse(TimeoutRetryInterceptor.shouldSplitTimeouts("POST", 30_000, 120_000, schedule))
        assertFalse(TimeoutRetryInterceptor.shouldSplitTimeouts("GET", 60_000, 120_000, schedule))
        assertFalse(TimeoutRetryInterceptor.shouldSplitTimeouts("GET", 6_000, 120_000, schedule))
        assertFalse(TimeoutRetryInterceptor.shouldSplitTimeouts("GET", 30_000, 0, schedule))
    }

    @Test
    fun `retries timed-out GET and evicts stalled connections until server responds`() {
        val accepts = AtomicInteger(0)
        val evictions = AtomicInteger(0)
        ServerSocket(0).use { server ->
            val thread = Thread {
                for (i in 0 until 2) {
                    val sock = server.accept()
                    val idx = accepts.incrementAndGet()
                    if (idx == 1) {
                        // Consume headers then stall longer than first attempt timeout (200ms).
                        Thread.sleep(600)
                        runCatching { sock.close() }
                    } else {
                        val out = sock.getOutputStream()
                        out.write(
                            ("HTTP/1.1 200 OK\r\n" +
                                "Content-Length: 2\r\n" +
                                "Connection: close\r\n\r\nok").toByteArray()
                        )
                        out.flush()
                        sock.close()
                    }
                }
            }
            thread.isDaemon = true
            thread.start()

            val client = OkHttpClient.Builder()
                .readTimeout(20, TimeUnit.SECONDS)
                .callTimeout(5, TimeUnit.SECONDS)
                .addInterceptor(
                    TimeoutRetryInterceptor(
                        evictConnections = { evictions.incrementAndGet() },
                        attemptTimeoutsMs = intArrayOf(200, 1_500),
                    ),
                )
                .build()

            val req = Request.Builder().url("http://127.0.0.1:${server.localPort}/gallery/1").build()
            client.newCall(req).execute().use { resp ->
                assertEquals(200, resp.code)
                assertEquals("ok", resp.body.string())
            }
            assertEquals(2, accepts.get())
            assertEquals(1, evictions.get())
        }
    }

    @Test(expected = SocketTimeoutException::class)
    fun `does not retry non-idempotent POST requests on timeout`() {
        val accepts = AtomicInteger(0)
        ServerSocket(0).use { server ->
            val thread = Thread {
                val sock = server.accept()
                accepts.incrementAndGet()
                Thread.sleep(500)
                runCatching { sock.close() }
            }
            thread.isDaemon = true
            thread.start()

            val client = OkHttpClient.Builder()
                .readTimeout(250, TimeUnit.MILLISECONDS)
                .callTimeout(5, TimeUnit.SECONDS)
                .addInterceptor(TimeoutRetryInterceptor(attemptTimeoutsMs = intArrayOf(150, 500)))
                .build()

            val req = Request.Builder()
                .url("http://127.0.0.1:${server.localPort}/post")
                .post("x=1".toRequestBody())
                .build()
            try {
                client.newCall(req).execute().close()
            } finally {
                assertEquals(1, accepts.get())
            }
        }
    }
}
