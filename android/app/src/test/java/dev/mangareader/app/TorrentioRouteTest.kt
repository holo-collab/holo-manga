package dev.mangareader.app

import java.util.concurrent.CopyOnWriteArrayList
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The route against a fake add-on: a local web server that answers like the real one. */
class TorrentioRouteTest {
    private val secret = "9f4c0b1d2e3a4f5061728394a5b6c7d8"
    private val seen = CopyOnWriteArrayList<String>()
    private val bodies = CopyOnWriteArrayList<String>()
    private var mobileData = false
    private val server = java.net.ServerSocket(0, 50, java.net.InetAddress.getByName("127.0.0.1")).also { ss ->
        Thread {
            while (!ss.isClosed) {
                val sock = try { ss.accept() } catch (_: Exception) { break }
                Thread { answer(sock) }.start()
            }
        }.apply { isDaemon = true }.start()
    }

    private fun answer(sock: java.net.Socket) = sock.use {
        val input = sock.getInputStream().buffered()
        fun line(): String {
            val sb = StringBuilder()
            while (true) {
                val c = input.read()
                if (c < 0 || c == '\n'.code) break
                if (c != '\r'.code) sb.append(c.toChar())
            }
            return sb.toString()
        }
        val first = line().split(' ')
        var length = 0
        while (true) {
            val h = line()
            if (h.isEmpty()) break
            if (h.startsWith("Content-Length:", true)) length = h.substringAfter(':').trim().toInt()
        }
        val body = if (length > 0) input.readNBytes(length).decodeToString() else ""
        val path = first[1]
        seen.add(first[0] + " " + path)
        if (body.isNotEmpty()) bodies.add(body)
        val (code, out) = when {
            !path.startsWith("/$secret/") -> 404 to ""
            path.startsWith("/$secret/feed") -> 200 to """{"items":[{"source_id":7340000001,"url":"kitsu:1","title":"One","thumbnail_url":"https://x/y.jpg","kind":1}],"more":true}"""
            path.startsWith("/$secret/details") -> 200 to """{"source_id":7340000001,"url":"kitsu:1","title":"One","status":2,"kind":1}"""
            path.startsWith("/$secret/episodes") -> 200 to """[{"url":"series/kitsu:1:1","name":"Episode 1","chapter_number":1.0,"date_upload":0}]"""
            path.startsWith("/$secret/videos") -> 200 to """[{"name":"Torrentio","lazy":false,"token":"tio|series/kitsu:1:1","videos":[]}]"""
            path.startsWith("/$secret/settings") -> 200 to """{"mobile_data":$mobileData}"""
            path.startsWith("/$secret/resolve") -> if (body.contains("bad")) 504 to """{"error":"Nobody is sharing this version right now. Pick another one."}""" else if (body.contains("foreign")) 200 to """{"token":"tio|foreign|1","url":"http://evil.example/x.mkv"}""" else 200 to """{"token":"tio|a|1","url":"http://127.0.0.1:${sock.localPort}/$secret/stream/a/1/x.mkv"}"""
            path.startsWith("/$secret/network") -> 200 to """{"metered":true,"blocked":true}"""
            path.startsWith("/$secret/close") -> 200 to "{}"
            path.startsWith("/$secret/stats") -> if (path.contains("hash=bbbbbbbb")) 200 to """{"state":"blocked","down_bps":0,"sharers":0,"have_bytes":0,"waited_ms":0,"error":"You are on mobile data."}""" else 200 to """{"state":"loading","down_bps":2048,"up_bps":10,"sharers":3,"have_bytes":4096,"file_bytes":99999,"waited_ms":1500,"since_last_byte_ms":40,"error":""}""" 
            else -> 404 to ""
        }
        val bytes = out.toByteArray()
        sock.getOutputStream().apply {
            write("HTTP/1.1 $code X\r\nContent-Type: application/json\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n".toByteArray())
            write(bytes)
            flush()
        }
    }
    private val base = "http://127.0.0.1:${server.localPort}/$secret"

    @After
    fun stop() = server.close()

    private fun route(metered: Boolean = false, base: String? = this.base) = TorrentioRoute({ base }, { metered })

    @Test
    fun the_reserved_sources_and_tokens_are_the_add_ons() {
        val r = route()
        assertTrue(r.owns(7_340_000_001L))
        assertTrue(r.owns(7_340_000_003L))
        assertFalse(r.owns(7_340_000_100L))
        assertFalse(r.owns(1234L))
        assertTrue(r.ownsToken("tio|abc|1"))
        assertFalse(r.ownsToken("7340000001|x"))
    }

    @Test
    fun an_address_of_the_running_add_on_is_recognised() {
        val r = route()
        assertTrue(r.ownsUrl("$base/stream/a/1/x.mkv"))
        assertFalse(r.ownsUrl("http://127.0.0.1:${server.localPort}/other/stream"))
        assertFalse(r.ownsUrl("https://example.com/video.mkv"))
        assertFalse(TorrentioRoute({ null }, { false }).ownsUrl("$base/stream/a/1/x.mkv"))
    }

    @Test
    fun a_feed_gives_the_titles_and_whether_there_is_more() {
        val (json, more, err) = route().feed(7_340_000_001L, 2, "sousou no frieren", 3)
        assertEquals("", err)
        assertTrue(more)
        assertTrue(json, json.startsWith("[") && json.contains("\"title\":\"One\""))
        val call = seen.single { it.contains("/feed") }
        assertTrue(call, call.contains("kind=search") && call.contains("page=3") && call.contains("query=sousou%20no%20frieren") || call.contains("query=sousou+no+frieren"))
        assertTrue(call, call.contains("source=7340000001"))
        assertTrue(call, call.startsWith("GET /$secret/feed"))
    }

    @Test
    fun popular_and_latest_lists_are_asked_by_name() {
        route().feed(7_340_000_001L, 0, "", 1)
        route().feed(7_340_000_001L, 1, "", 1)
        assertTrue(seen.any { it.contains("kind=popular") })
        assertTrue(seen.any { it.contains("kind=latest") })
    }

    @Test
    fun a_title_its_episodes_and_its_versions_come_through() {
        val r = route()
        assertTrue(r.details(7_340_000_001L, "kitsu:1").first.contains("\"status\":2"))
        assertTrue(r.chapters(7_340_000_001L, "kitsu:1").first.contains("series/kitsu:1:1"))
        assertTrue(r.videos(7_340_000_001L, "series/kitsu:1:1").first.contains("\"token\":\"tio|series/kitsu:1:1\""))
        assertTrue(seen.any { it.contains("url=kitsu%3A1") })
    }

    @Test
    fun a_server_that_is_not_lazy_has_nothing_more_to_load() {
        assertEquals("[]" to "", route().loadHoster("tio|series/kitsu:1:1"))
        assertEquals("[]", route().filters())
    }

    @Test
    fun the_adds_ons_own_sentence_is_the_error() {
        val (json, err) = route().resolve("bad")
        assertEquals("{}", json)
        assertEquals("Nobody is sharing this version right now. Pick another one.", err)
    }

    @Test
    fun resolve_gives_the_address_to_play() {
        val (json, err) = route().resolve("tio|a|1")
        assertEquals("", err)
        assertTrue(json, json.contains("/stream/a/1/x.mkv"))
    }

    @Test
    fun on_mobile_data_with_it_off_resolve_does_not_ask_the_add_on() {
        mobileData = false
        val (json, err) = route(metered = true).resolve("tio|a|1")
        assertEquals("{}", json)
        assertEquals("Playing from torrents is off on mobile data. You can change it in Add-ons, Torrentio.", err)
        assertFalse(seen.any { it.contains("/resolve") })
    }

    @Test
    fun on_mobile_data_with_it_on_resolve_goes_ahead() {
        mobileData = true
        val (_, err) = route(metered = true).resolve("tio|a|1")
        assertEquals("", err)
        assertTrue(seen.any { it.contains("/resolve") })
    }

    @Test
    fun without_the_add_on_the_person_is_told_where_to_get_it() {
        val r = route(base = null)
        assertEquals("Needs Torrentio. Get it in Add-ons.", r.feed(7_340_000_001L, 0, "", 1).third)
        assertEquals("Needs Torrentio. Get it in Add-ons.", r.chapters(7_340_000_001L, "kitsu:1").second)
        assertEquals("Needs Torrentio. Get it in Add-ons.", r.resolve("tio|a|1").second)
    }

    @Test
    fun an_add_on_that_cannot_be_reached_gives_a_plain_sentence() {
        val r = TorrentioRoute({ "http://127.0.0.1:1/$secret" }, { false })
        val err = r.details(7_340_000_001L, "kitsu:1").second
        assertEquals("The add-on is not answering. Try again.", err)
    }

    @Test
    fun the_connection_kind_is_told_to_the_add_on() {
        val client = TorrentioClient(base)
        assertTrue(client.network(true).isSuccess)
        assertTrue(client.network(false).isSuccess)
        assertEquals(listOf("""{"metered":true}""", """{"metered":false}"""), bodies.toList())
        assertTrue(seen.all { it.startsWith("POST /$secret/network") })
    }

    @Test
    fun closing_the_player_tells_the_add_on() {
        TorrentioClient(base).close()
        assertTrue(seen.contains("POST /$secret/close"))
    }

    @Test
    fun a_request_without_the_secret_is_not_what_the_route_sends() {
        route().details(7_340_000_001L, "kitsu:1")
        assertTrue(seen.all { it.contains("/$secret/") })
    }

    @Test
    fun the_player_waits_two_minutes_for_a_part_that_has_not_arrived() {
        assertEquals(120_000, TorrentioRoute.READ_LIMIT_MS)
    }

    @Test
    fun the_numbers_of_the_version_that_loads_go_to_the_app_whole() {
        // The add-on's own answer, every field in it (the app's core reads state "error" and the dry-spell number).
        val got = JSONObject(route().stats("a".repeat(40)) ?: "")
        assertEquals(listOf(2048L, 3L, 4096L, 1500L, 40L), listOf("down_bps", "sharers", "have_bytes", "waited_ms", "since_last_byte_ms").map { got.getLong(it) })
        assertEquals("loading", got.getString("state"))
        assertTrue(seen.any { it == "GET /$secret/stats?hash=${"a".repeat(40)}" })
        assertEquals("blocked", JSONObject(route().stats("b".repeat(40)) ?: "").getString("state"))
    }

    @Test
    fun asking_for_the_numbers_never_starts_the_add_on() {
        var started = 0
        val r = TorrentioRoute({ started++; base }, { false }, peek = { null })
        assertEquals(null, r.stats("a".repeat(40)))
        assertEquals(0, started)
        assertFalse(seen.any { it.contains("/stats") })
    }

    @Test
    fun the_settings_the_app_keeps_reach_the_add_on_and_again_after_every_start() {
        val wanted = """{"store_limit_bytes":5000000000,"up_limit_bps":250000,"mobile_data":true,"torrentio_base":"https://torrentio.strem.fun"}"""
        var running: String? = null
        var starts = 0
        val r = TorrentioRoute({ starts++; running = running ?: base; running }, { true }, peek = { running })
        // Not running yet: kept, nothing sent, nothing started.
        r.settings(wanted)
        assertEquals(0, starts)
        assertTrue(seen.toString(), seen.none { it.contains("/settings") })
        // The first call that starts it sends them, then the connection's word (mobile data setting and metered meet there).
        r.chapters(7_340_000_001L, "x")
        assertEquals(1, starts)
        assertTrue("$seen $bodies", seen.contains("POST /$secret/settings") && bodies.contains(wanted))
        assertTrue(seen.toString(), seen.contains("POST /$secret/network"))
        // A change while it runs goes at once.
        seen.clear(); bodies.clear()
        val changed = wanted.replace("250000", "0")
        r.settings(changed)
        assertTrue("$seen $bodies", seen.contains("POST /$secret/settings") && bodies.contains(changed))
        assertTrue(seen.toString(), seen.contains("POST /$secret/network"))
        // Stopped and started again (a new port): the same settings go again, on that start.
        seen.clear(); bodies.clear()
        running = null
        val second = "http://localhost:${server.localPort}/$secret"
        val r2 = TorrentioRoute({ running = running ?: second; running }, { false }, peek = { running })
        r2.settings(changed)
        r2.chapters(7_340_000_001L, "x")
        assertTrue("$seen $bodies", seen.contains("POST /$secret/settings") && bodies.contains(changed))
        // Asking again on the same start does not send them again.
        seen.clear()
        r2.chapters(7_340_000_001L, "x")
        assertTrue(seen.toString(), seen.none { it.contains("/settings") })
    }

    @Test
    fun closing_through_the_route_tells_a_running_add_on_and_only_that() {
        route().closeTorrent()
        assertTrue(seen.contains("POST /$secret/close"))
        seen.clear()
        TorrentioRoute({ base }, { false }, peek = { null }).closeTorrent()
        assertTrue(seen.isEmpty())
    }

    @Test
    fun the_app_waits_longer_than_the_add_on_does_so_its_own_sentence_arrives() {
        // The add-on waits up to 90 s for a version's details and the client 100 s; the player's
        // step must outlast both, or "The site did not answer" hides the real reason.
        assertTrue(TorrentioRoute.resolveWaitS("tio|a|1", 10) * 1000 > TorrentioClient.RESOLVE_MS)
        assertTrue(TorrentioRoute.videosWaitS(7_340_000_002L, 10) * 1000 > TorrentioClient.CATALOGUE_MS)
        // Every other source keeps the ordinary step.
        assertEquals(10L, TorrentioRoute.resolveWaitS("123|a|1", 10))
        assertEquals(10L, TorrentioRoute.videosWaitS(1234L, 10))
    }

    @Test
    fun an_address_that_is_not_the_add_ons_own_is_an_error_not_a_video() {
        val (json, err) = route().resolve("tio|foreign|1")
        assertEquals("{}", json)
        assertTrue(err, err.contains("not its own"))
        // Its own address is passed on as before.
        val (ok, none) = route().resolve("tio|a|1")
        assertEquals("", none)
        assertTrue(ok.contains("/stream/a/1/x.mkv"))
    }
}
