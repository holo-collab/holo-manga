package dev.mangareader.app

import java.net.ServerSocket
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.URL
import java.util.concurrent.CopyOnWriteArrayList

/** One playback is one group of streams: the picture and its separate sound playlists answer together. */
class StreamProxyGroupTest {
    private lateinit var upstream: ServerSocket
    private val seen = CopyOnWriteArrayList<Pair<String, String?>>() // path, Referer
    private lateinit var base: String
    private val proxy by lazy { StreamProxy(OkHttpClient()) }

    @Before
    fun start() {
        upstream = ServerSocket(0, 16, java.net.InetAddress.getByName("127.0.0.1"))
        Thread({
            while (!upstream.isClosed) {
                val sock = try { upstream.accept() } catch (_: Exception) { break }
                Thread {
                    sock.use {
                        val r = it.getInputStream().bufferedReader(Charsets.ISO_8859_1)
                        val path = (r.readLine() ?: return@use).split(" ")[1]
                        var referer: String? = null
                        while (true) {
                            val l = r.readLine() ?: break
                            if (l.isEmpty()) break
                            if (l.startsWith("Referer:", ignoreCase = true)) referer = l.substringAfter(":").trim()
                        }
                        seen += path to referer
                        val body = if (path.endsWith(".m3u8")) "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\n${path.removeSuffix(".m3u8")}-0.ts\n#EXT-X-ENDLIST\n".toByteArray() else ByteArray(16) { 1 }
                        val o = it.getOutputStream()
                        o.write("HTTP/1.1 200 OK\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray())
                        o.write(body); o.flush()
                    }
                }.start()
            }
        }, "test-upstream").apply { isDaemon = true }.start()
        base = "http://127.0.0.1:${upstream.localPort}"
    }

    @After
    fun shutDown() { upstream.close(); proxy.clear() }

    private fun get(url: String): Pair<Int, String> {
        val c = URL(url).openConnection() as HttpURLConnection
        return try {
            val code = c.responseCode
            code to (if (code == 200) c.inputStream.readBytes().toString(Charsets.ISO_8859_1) else "")
        } finally { c.disconnect() }
    }

    @Test
    fun the_picture_and_two_sound_streams_all_answer_and_the_next_video_clears_the_whole_group() {
        val h = mapOf("Referer" to "https://site.example/")
        val g = proxy.prepareGroup("$base/pic.m3u8", listOf("$base/ja.m3u8", "$base/en.m3u8"), h)
        assertEquals(2, g.sound.size)
        assertEquals(3, proxy.openStreams())
        for (p in listOf(g.picture) + g.sound) {
            val (code, text) = get(p.target)
            assertEquals(p.target, 200, code)
            assertTrue(text, text.contains("#EXTINF"))
            // The piece named in the playlist goes through the relay too, with the stream's headers.
            val piece = text.lines().first { it.startsWith("http") }
            assertEquals(200, get(piece).first)
        }
        assertTrue(seen.all { it.second == "https://site.example/" })
        val next = proxy.prepareGroup("$base/next.m3u8", emptyList(), h)
        assertEquals(1, proxy.openStreams())
        for (old in listOf(g.picture) + g.sound) assertEquals(404, get(old.target).first)
        assertEquals(200, get(next.picture.target).first)
    }

    @Test
    fun the_sound_read_ahead_does_not_wipe_the_pictures_pieces() {
        // VOE: the picture and its sound are separate playlists, each read ahead into its own folder.
        val dir = java.nio.file.Files.createTempDirectory("relay-ahead").toFile()
        val relay = StreamProxy(OkHttpClient(), dir)
        try {
            val g = relay.prepareGroup("$base/pic.m3u8", listOf("$base/ja.m3u8"), emptyMap())
            val pic = get(g.picture.target).second
            Thread.sleep(500) // the picture's first piece is stored
            get(g.sound.single().target) // the sound starts its own read-ahead
            Thread.sleep(500)
            val piece = pic.lines().first { it.startsWith("http") }
            val (code, body) = get(piece)
            assertEquals("the picture's piece still answers after the sound started", 200, code)
            assertEquals(16, body.length)
        } finally {
            relay.clear()
            dir.deleteRecursively()
        }
    }

    @Test
    fun recovers_from_403_when_cdn_requires_origin_matching_referer() {
        val strict = ServerSocket(0, 16, java.net.InetAddress.getByName("127.0.0.1"))
        val origins = CopyOnWriteArrayList<String?>()
        Thread({
            while (!strict.isClosed) {
                val sock = try { strict.accept() } catch (_: Exception) { break }
                Thread {
                    sock.use {
                        val r = it.getInputStream().bufferedReader(Charsets.ISO_8859_1)
                        val line = r.readLine() ?: return@use
                        val path = line.split(" ")[1]
                        var origin: String? = null
                        while (true) {
                            val l = r.readLine() ?: break
                            if (l.isEmpty()) break
                            if (l.startsWith("Origin:", ignoreCase = true)) origin = l.substringAfter(":").trim()
                        }
                        origins += origin
                        val o = it.getOutputStream()
                        if (origin != "https://site.example") {
                            o.write("HTTP/1.1 403 Forbidden\r\nContent-Length: 6\r\nConnection: close\r\n\r\ndenied".toByteArray())
                        } else {
                            val body = if (path.endsWith(".m3u8")) "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\nseg.ts\n#EXT-X-ENDLIST\n".toByteArray() else ByteArray(16) { 2 }
                            o.write("HTTP/1.1 200 OK\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray())
                            o.write(body)
                        }
                        o.flush()
                    }
                }.start()
            }
        }, "test-strict-upstream").apply { isDaemon = true }.start()
        try {
            val strictUrl = "http://127.0.0.1:${strict.localPort}/strict.m3u8"
            val p = proxy.prepare(strictUrl, mapOf("Referer" to "https://site.example/watch/1"))
            val (code, text) = get(p.target)
            assertEquals(200, code)
            assertTrue(text.contains("#EXTINF"))
            val piece = text.lines().first { it.startsWith("http") }
            assertEquals(200, get(piece).first)
            // First request lacked Origin -> 403 -> retry added Origin=https://site.example -> remembered for segment!
            assertEquals(listOf(null, "https://site.example", "https://site.example"), origins)
        } finally {
            strict.close()
        }
    }
}
