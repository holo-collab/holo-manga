package dev.mangareader.app

import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.net.HttpURLConnection
import java.net.InetAddress
import java.net.ServerSocket
import java.net.URL
import java.nio.file.Files
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger

/** Verifies StreamProxy HLS segment E2EE cache hit and clean upstream fallback. */
class StreamProxyHlsCacheTest {
    private lateinit var upstream: ServerSocket
    private lateinit var base: String
    private val requestedPaths = CopyOnWriteArrayList<String>()
    private val upstreamBytes = ByteArray(16) { (0x40 + it).toByte() }
    private val cachedBytes = ByteArray(16) { (0x10 + it).toByte() }

    @Before
    fun start() {
        upstream = ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))
        Thread({
            while (!upstream.isClosed) {
                val sock = try { upstream.accept() } catch (_: Exception) { break }
                Thread {
                    sock.use {
                        val r = it.getInputStream().bufferedReader(Charsets.ISO_8859_1)
                        val line = r.readLine() ?: return@use
                        val path = line.split(" ")[1]
                        while (true) {
                            val l = r.readLine() ?: break
                            if (l.isEmpty()) break
                        }
                        requestedPaths += path
                        val body = if (path.endsWith(".m3u8")) {
                            "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\n${path.removeSuffix(".m3u8")}-0.ts\n#EXT-X-ENDLIST\n".toByteArray()
                        } else {
                            upstreamBytes
                        }
                        val o = it.getOutputStream()
                        o.write("HTTP/1.1 200 OK\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray())
                        o.write(body)
                        o.flush()
                    }
                }.start()
            }
        }, "hls-cache-test-upstream").apply { isDaemon = true }.start()
        base = "http://127.0.0.1:${upstream.localPort}"
    }

    @After
    fun stop() {
        upstream.close()
    }

    private fun getBytes(url: String): Pair<Int, ByteArray> {
        val c = URL(url).openConnection() as HttpURLConnection
        return try {
            val code = c.responseCode
            code to (if (code == 200) c.inputStream.readBytes() else ByteArray(0))
        } finally {
            c.disconnect()
        }
    }

    @Test
    fun cache_hit_serves_cached_bytes_without_upstream_segment_fetch() {
        val dir = Files.createTempDirectory("hls-cache-hit").toFile()
        val calls = AtomicInteger(0)
        val seenHeaders = CopyOnWriteArrayList<Map<String, String>>()
        val relay = StreamProxy(
            OkHttpClient(),
            dir,
            hlsCacheFetch = { ep, seg, hdrs ->
                calls.incrementAndGet()
                seenHeaders += hdrs
                if (ep.endsWith("/hit.m3u8") && seg.endsWith("/hit-0.ts")) cachedBytes else null
            },
        )
        try {
            val p = relay.prepare("$base/hit.m3u8", mapOf("Referer" to "https://anime.example/"))
            val (mCode, mBytes) = getBytes(p.target)
            assertEquals(200, mCode)
            val segUrl = mBytes.toString(Charsets.ISO_8859_1).lines().first { it.startsWith("http") }
            val (sCode, sBytes) = getBytes(segUrl)
            assertEquals(200, sCode)
            assertArrayEquals(cachedBytes, sBytes)
            assertTrue("expected cache hook to be called", calls.get() >= 1)
            assertTrue(seenHeaders.any { it["Referer"] == "https://anime.example/" })
            assertTrue(
                "segment should not be fetched from upstream on cache hit: $requestedPaths",
                requestedPaths.none { it.endsWith("/hit-0.ts") },
            )
        } finally {
            relay.clear()
            dir.deleteRecursively()
        }
    }

    @Test
    fun cache_miss_and_error_fall_back_cleanly_to_upstream() {
        val dir = Files.createTempDirectory("hls-cache-miss").toFile()
        val relay = StreamProxy(
            OkHttpClient(),
            dir,
            hlsCacheFetch = { ep, _, _ ->
                if (ep.endsWith("/err.m3u8")) error("boom") else null
            },
        )
        try {
            for (name in listOf("miss", "err")) {
                val p = relay.prepare("$base/$name.m3u8", emptyMap())
                val (mCode, mBytes) = getBytes(p.target)
                assertEquals(200, mCode)
                val segUrl = mBytes.toString(Charsets.ISO_8859_1).lines().first { it.startsWith("http") }
                val (sCode, sBytes) = getBytes(segUrl)
                assertEquals(200, sCode)
                assertArrayEquals("upstream fallback for $name", upstreamBytes, sBytes)
                assertTrue(requestedPaths.any { it.endsWith("/$name-0.ts") })
            }
        } finally {
            relay.clear()
            dir.deleteRecursively()
        }
    }
}
