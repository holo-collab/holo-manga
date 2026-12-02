package holo

import com.sun.net.httpserver.HttpServer
import java.net.InetSocketAddress
import java.net.URI
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

class RelayTest {
    @Test
    fun a_stream_played_through_the_relay_gets_the_extensions_headers_on_every_piece() {
        val seen = CopyOnWriteArrayList<String>()
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { ex ->
            seen += "${ex.requestURI.path} ${ex.requestHeaders.getFirst("Referer")}"
            val body = when (ex.requestURI.path) {
                "/v/list.m3u8" -> "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\npiece0.ts\n#EXT-X-ENDLIST\n".toByteArray()
                else -> ByteArray(188) { if (it == 0) 0x47 else 0 }
            }
            ex.sendResponseHeaders(if (ex.requestHeaders.getFirst("Referer") == null) 403 else 200, body.size.toLong())
            ex.responseBody.use { it.write(body) }
        }
        server.start()
        try {
            val upstream = "http://127.0.0.1:${server.address.port}/v/list.m3u8"
            val local = relay(upstream, mapOf("Referer" to "https://kwik.cx/e/x"))
            assertTrue(local.startsWith("http://127.0.0.1:"), local)
            val playlist = URI(local).toURL().readText()
            val piece = playlist.lines().first { it.isNotBlank() && !it.startsWith("#") }
            assertTrue(piece.startsWith("http://127.0.0.1:"), "pieces come through the relay too: $piece")
            assertEquals(188, URI(piece).toURL().readBytes().size)
            assertEquals(listOf("/v/list.m3u8 https://kwik.cx/e/x", "/v/piece0.ts https://kwik.cx/e/x"), seen.distinct())
        } finally {
            server.stop(0)
        }
    }
}
