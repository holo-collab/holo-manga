package dev.mangareader.app

import android.util.Log
import okhttp3.Headers
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.BufferedInputStream
import java.io.File
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/**
 * A relay on 127.0.0.1 between Android's MediaPlayer and a video server.
 *
 * MediaPlayer only speaks HTTP/1.1 and some video servers (AnimePahe's) refuse that;
 * the relay fetches with the app's OkHttp client (HTTP/2, shared cookies, Cloudflare
 * solving) and adds the extension's headers to every request. HLS playlists are
 * rewritten so their pieces, keys and variant playlists also come through the relay.
 * MP4 range requests pass straight through, so seeking works.
 */
class StreamProxy(
    private val client: OkHttpClient,
    private val readAheadRoot: File? = null,
    /** Called with a host whose answer was a web page: true when the next lookup will ask the secure service. */
    private val distrust: (String) -> Boolean = { false },
    /** Optional zero-upload E2EE HLS segment cache hook (holo-server Disk / opt-in R2/S3). */
    private val hlsCacheFetch: ((epUrl: String, segUrl: String, headers: Map<String, String>) -> ByteArray?)? = null,
) {
    /** The local address to play, or the plain words of why this address cannot be played. */
    class Prepared(val target: String, val problem: String?)

    private class Session(@Volatile var headers: Headers) {
        /** The stream being read ahead, by its playlist address, and each piece's place in it. */
        var ahead: ReadAhead? = null
        var aheadUrl: String? = null
        var index: Map<String, Int> = emptyMap()
        var pieceType = "video/mp2t"
        /** The read-ahead folder's name, so the other streams of the same playback keep their own. */
        var aheadDir: String? = null
    }

    private val sessions = ConcurrentHashMap<String, Session>()
    private val pool = Executors.newCachedThreadPool { r -> Thread(r, "holo-relay").apply { isDaemon = true } }
    @Volatile private var server: ServerSocket? = null

    /** Returns the local address MediaPlayer should open for [url]. */
    fun register(url: String, headers: Map<String, String>): String = prepare(url, headers).target

    /**
     * Opens the way for [url] and looks at what the site answers (its type and first bytes) before the
     * player is told anything: a playlist is handed over as a playlist whatever its address ends in, and a
     * web page (a provider's block page, an expired link) is not handed to the player as a video. Blocking:
     * call it off the main thread.
     */
    fun prepare(url: String, headers: Map<String, String>): Prepared {
        clear() // one video at a time
        return prepareKeeping(url, headers)
    }

    /** One playback: the picture and its separate sound playlists. */
    class Group(val picture: Prepared, val sound: List<Prepared>)

    /**
     * Opens the way for a picture and its separate sound playlists together. Whatever an earlier playback
     * registered goes first, once; the picture and each sound stream then stay side by side (each one
     * clearing the others made the player's later requests for the sound playlist fail). A sound stream
     * that cannot be prepared is left out.
     */
    fun prepareGroup(url: String, sound: List<String>, headers: Map<String, String>): Group {
        clear()
        if (sound.isEmpty()) {
            val picture = prepareKeeping(url, headers)
            return Group(picture, emptyList())
        }
        // Probe picture and separate audio streams in parallel so multi-audio episodes don't stall serially.
        val soundFutures = sound.map { u -> pool.submit<Prepared> { prepareKeeping(u, headers) } }
        val picture = prepareKeeping(url, headers)
        if (picture.problem != null) {
            soundFutures.forEach { it.cancel(true) }
            return Group(picture, emptyList())
        }
        val readySound = soundFutures.mapNotNull { f ->
            try { f.get().takeIf { it.problem == null } } catch (_: Exception) { null }
        }
        return Group(picture, readySound)
    }

    /** How many streams are open now (for tests). */
    internal fun openStreams(): Int = sessions.size

    private fun prepareKeeping(url: String, headers: Map<String, String>): Prepared {
        val port = ensureServer()
        val id = UUID.randomUUID().toString().replace("-", "")
        val session = Session(normalizeHeaders(headers))
        sessions[id] = session
        var kind = if (isPlaylistAddress(url)) null else probe(url, session)
        if (kind == StreamKind.WEB_PAGE) {
            // A provider that answers for a blocked site hands out its own page: ask the secure lookup and look again.
            val host = url.toHttpUrlOrNull()?.host
            if (host != null && distrust(host)) {
                client.connectionPool.evictAll()
                kind = probe(url, session)
            }
        }
        if (kind == StreamKind.HLS) sniffedPlaylists.add(url)
        return Prepared(localUrl(port, id, url), if (kind == StreamKind.WEB_PAGE) PlayWords.WEB_PAGE else null)
    }

    /** Addresses whose answer turned out to be a playlist although the address does not say so. */
    private val sniffedPlaylists = ConcurrentHashMap.newKeySet<String>()

    private val probeClient by lazy { client.newBuilder().callTimeout(8, java.util.concurrent.TimeUnit.SECONDS).build() }

    /** What [url] really is, from the first bytes of its answer; null when it did not answer well (the player will say why). */
    private fun probe(url: String, s: Session): StreamKind? = try {
        executeWith403Recovery(probeClient, url, s, "bytes=0-${StreamKind.HEAD_BYTES - 1}", head = false).use { r ->
            if (!r.isSuccessful) {
                Log.i(TAG, "first look at ${LogSafe.address(url)}: HTTP ${r.code}")
                null
            } else {
                val src = r.body.source()
                src.request(StreamKind.HEAD_BYTES.toLong())
                val head = src.buffer.snapshot(minOf(StreamKind.HEAD_BYTES.toLong(), src.buffer.size).toInt()).toByteArray()
                val type = r.header("Content-Type").orEmpty()
                StreamKind.of(type, head).also {
                    Log.i(TAG, "first look at ${LogSafe.address(url)}: ${it.name}, type=$type, first bytes ${head.take(8).joinToString("") { b -> "%02x".format(b) }}, ends in ${LogSafe.ending(url)}")
                }
            }
        }
    } catch (e: Exception) {
        Log.w(TAG, "first look at ${LogSafe.address(url)} failed: ${e.javaClass.simpleName}")
        null
    }

    fun clear() {
        sessions.values.forEach { s -> synchronized(s) { s.ahead?.close() } }
        sessions.clear()
    }

    /**
     * Starts fetching a stream's pieces ahead of the player, into one folder per stream
     * (the open streams' folders stay, so reopening is instant; any older one goes).
     */
    private fun startReadAhead(s: Session, upstream: String, text: String, base: String) {
        val root = readAheadRoot ?: return
        if (!text.contains("#EXTINF")) return // a list of qualities, not of pieces
        synchronized(s) {
            if (s.aheadUrl == upstream) return
            val list = ArrayList<Pair<String, Key?>>()
            rewritePlaylist(text, base, onPiece = { u, k -> list += u to k }) { _, _ -> "" }
            if (list.isEmpty()) return
            root.mkdirs()
            if (root.usableSpace < (1L shl 30)) {
                Log.i(TAG, "read-ahead off: under 1 GB free")
                return
            }
            val name = Integer.toHexString(upstream.hashCode()) + "-" + list.size
            // Folders of streams still open stay: the picture and its separate sound read ahead side by side.
            val inUse = sessions.values.mapNotNull { it.aheadDir }.toSet() + name
            root.listFiles()?.filter { it.name !in inUse }?.forEach { it.deleteRecursively() }
            s.ahead?.close()
            val t0 = android.os.SystemClock.elapsedRealtime()
            s.index = list.withIndex().associate { (i, p) -> p.first to i }
            s.pieceType = if (text.contains("#EXT-X-MAP")) "video/mp4" else "video/mp2t"
            s.aheadUrl = upstream
            s.aheadDir = name
            s.ahead = ReadAhead(File(root, name), list.size, fetch = { i -> fetchPiece(list[i].first, list[i].second, s) },
                onCaughtUp = { n -> Log.i(TAG, "read-ahead caught up: $n of ${list.size} pieces stored, ${android.os.SystemClock.elapsedRealtime() - t0} ms after start") })
        }
    }

    /** One piece as the player should get it: decrypted (with the audio label fixed) when the stream is locked. */
    private fun fetchPiece(url: String, key: Key?, s: Session): ByteArray {
        val ep = s.aheadUrl
        val fetchHook = hlsCacheFetch
        val cached = if (ep != null && fetchHook != null) {
            val hMap = LinkedHashMap<String, String>()
            for (i in 0 until s.headers.size) {
                hMap[s.headers.name(i)] = s.headers.value(i)
            }
            runCatching { fetchHook(ep, url, hMap) }.getOrNull()
        } else {
            null
        }
        val data = cached ?: client.newCall(Request.Builder().url(url).headers(s.headers).build()).execute().use { r ->
            if (!r.isSuccessful) throw java.io.IOException("HTTP ${r.code}")
            r.body.bytes()
        }
        if (key == null) return data
        val k = keyFor(key.url, s)
        return decryptAes128(data, k, pickIv(data, k, key.ivHex, url)).also { patchAacMainToLc(it) }
    }

    private fun keyFor(keyUrl: String, s: Session): ByteArray =
        keyCache[keyUrl] ?: client.newCall(Request.Builder().url(keyUrl).headers(s.headers).build()).execute().use { r ->
            if (!r.isSuccessful) throw java.io.IOException("key HTTP ${r.code}")
            r.body.bytes()
        }.also { keyCache[keyUrl] = it }

    /** Answers a piece request from the read-ahead; false when this piece is not part of one. */
    private fun fromReadAhead(out: OutputStream, method: String, upstream: String, s: Session): Boolean {
        if (method != "GET") return false
        val (ra, i, type) = synchronized(s) { Triple(s.ahead, s.index[upstream], s.pieceType) }
        if (ra == null || i == null) return false
        val data = try {
            ra.get(i)
        } catch (e: java.io.IOException) {
            Log.w(TAG, "read-ahead piece $i: ${e.message}")
            respond(out, 502, "Bad Gateway", emptyList(), null)
            return true
        }
        respond(out, 200, "OK", listOf("Content-Type" to type, "Content-Length" to data.size.toString()), data.inputStream())
        return true
    }

    private fun b64(v: String) = java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(v.toByteArray())
    private fun unb64(v: String) = String(java.util.Base64.getUrlDecoder().decode(v))

    private fun localUrl(port: Int, id: String, upstream: String, key: Key? = null): String {
        // MediaPlayer picks its HLS reader from ".m3u8" in the address.
        val tail = if (looksLikePlaylist(upstream)) "/index.m3u8" else "/media.ts"
        val q = if (key != null) "?k=${b64(key.url)}&iv=${key.ivHex}" else ""
        return "http://127.0.0.1:$port/$id/${b64(upstream)}$tail$q"
    }

    private val keyCache = ConcurrentHashMap<String, ByteArray>()

    /**
     * Recently played pieces (decrypted) and playlists, so reopening an episode near where it
     * stopped does not download them again. Memory only; gone when the app closes.
     */
    private val pieces = ByteLru(64L shl 20)
    private class CachedPlaylist(val text: String, val finalUrl: String, val at: Long)
    private val playlists = ConcurrentHashMap<String, CachedPlaylist>()

    private fun freshPlaylist(upstream: String): CachedPlaylist? =
        playlists[upstream]?.takeIf { android.os.SystemClock.elapsedRealtime() - it.at < 3_600_000 }

    private fun looksLikePlaylist(u: String): Boolean = isPlaylistAddress(u) || u in sniffedPlaylists

    @Synchronized
    private fun ensureServer(): Int {
        server?.let { if (!it.isClosed) return it.localPort }
        val s = ServerSocket(0, 16, InetAddress.getByName("127.0.0.1"))
        server = s
        Thread({
            while (!s.isClosed) {
                val sock = try { s.accept() } catch (_: Exception) { break }
                pool.execute { serve(sock) }
            }
        }, "holo-relay-accept").apply { isDaemon = true }.start()
        return s.localPort
    }

    private fun serve(sock: Socket) {
        sock.use { so ->
            try {
                so.soTimeout = 30_000
                val input = BufferedInputStream(so.getInputStream())
                val out = so.getOutputStream()
                val requestLine = readLine(input) ?: return
                var range: String? = null
                while (true) {
                    val line = readLine(input) ?: break
                    if (line.isEmpty()) break
                    val c = line.indexOf(':')
                    if (c > 0 && line.substring(0, c).trim().equals("range", true)) range = line.substring(c + 1).trim()
                }
                val parts = requestLine.split(' ')
                val method = parts.getOrNull(0) ?: "GET"
                val full = parts.getOrNull(1) ?: "/"
                val path = full.substringBefore('?')
                val query = full.substringAfter('?', "").split('&').mapNotNull {
                    val i = it.indexOf('='); if (i > 0) it.substring(0, i) to it.substring(i + 1) else null
                }.toMap()
                val seg = path.trimStart('/').split('/')
                val session = sessions[seg.getOrNull(0) ?: ""]
                val upstream = seg.getOrNull(1)?.let { try { unb64(it) } catch (_: Exception) { null } }
                if (session == null || upstream == null) {
                    respond(out, 404, "Not Found", emptyList(), null)
                    return
                }
                val keyUrl = query["k"]?.let { try { unb64(it) } catch (_: Exception) { null } }
                if (range == null && fromReadAhead(out, method, upstream, session)) return
                if (keyUrl != null) {
                    relayDecrypted(out, method, upstream, keyUrl, query["iv"].orEmpty(), session)
                } else {
                    relay(out, method, upstream, range, session, seg[0], so.localPort)
                }
            } catch (e: Exception) {
                Log.w(TAG, "relay: ${e.message}")
            }
        }
    }

    private fun relay(out: OutputStream, method: String, upstream: String, range: String?, s: Session, id: String, port: Int) {
        if (method == "GET" && range == null) {
            freshPlaylist(upstream)?.let { pl ->
                startReadAhead(s, upstream, pl.text, pl.finalUrl)
                val rewritten = rewritePlaylist(pl.text, pl.finalUrl) { u, k -> localUrl(port, id, u, k) }.toByteArray()
                respond(out, 200, "OK", listOf("Content-Type" to "application/vnd.apple.mpegurl", "Content-Length" to rewritten.size.toString()), rewritten.inputStream())
                return
            }
            pieces.get(upstream)?.let { data ->
                respond(out, 200, "OK", listOf("Content-Type" to "video/mp2t", "Content-Length" to data.size.toString()), data.inputStream())
                return
            }
        }
        executeWith403Recovery(client, upstream, s, range, head = method == "HEAD").use { resp ->
            val body = resp.body
            val type = resp.header("Content-Type").orEmpty()
            val isPlaylist = looksLikePlaylist(upstream) || type.contains("mpegurl", true) ||
                (method == "GET" && range == null && resp.isSuccessful && startsLikePlaylist(body))
            if (isPlaylist && resp.isSuccessful && method != "HEAD") {
                val text = body.string()
                val base = resp.request.url.toString()
                playlists[upstream] = CachedPlaylist(text, base, android.os.SystemClock.elapsedRealtime())
                startReadAhead(s, upstream, text, base)
                val rewritten = rewritePlaylist(text, base) { u, k -> localUrl(port, id, u, k) }.toByteArray()
                respond(out, 200, "OK", listOf("Content-Type" to "application/vnd.apple.mpegurl", "Content-Length" to rewritten.size.toString()), rewritten.inputStream())
                return
            }
            val headers = mutableListOf<Pair<String, String>>()
            for (h in listOf("Content-Length", "Content-Range", "Accept-Ranges", "Last-Modified")) {
                resp.header(h)?.let { headers += h to it }
            }
            // Some hosts disguise video pieces as images; tell the player what they are.
            headers += "Content-Type" to if (type.startsWith("image/", true) || type.isEmpty()) "video/mp2t" else type
            if (resp.header("Accept-Ranges") == null && resp.code == 206) headers += "Accept-Ranges" to "bytes"
            val len = body.contentLength()
            if (method == "GET" && range == null && resp.code == 200 && len in 1..(8L shl 20)) {
                // A whole stream piece: keep it for the next time this part is played.
                val data = body.bytes()
                pieces.put(upstream, data)
                respond(out, 200, resp.message.ifEmpty { "OK" }, headers, data.inputStream())
                return
            }
            respond(out, resp.code, resp.message.ifEmpty { "OK" }, headers, if (method == "HEAD") null else body.byteStream())
        }
    }

    private fun executeWith403Recovery(
        httpClient: OkHttpClient,
        upstream: String,
        s: Session,
        range: String?,
        head: Boolean,
    ): okhttp3.Response {
        fun buildReq(hdrs: Headers): Request = Request.Builder().url(upstream).headers(hdrs).apply {
            if (range != null) header("Range", range)
            if (head) head()
        }.build()

        val initial = s.headers
        val first = httpClient.newCall(buildReq(initial)).execute()
        if (first.code != 403 || isChallengeResponse(first)) return first
        val fallback = fallbackHeadersFor403(upstream, initial) ?: return first
        first.close()
        val retry = httpClient.newCall(buildReq(fallback)).execute()
        if (retry.isSuccessful) {
            Log.i(TAG, "403 recovery succeeded for ${LogSafe.address(upstream)} (HTTP ${retry.code})")
            s.headers = fallback
        }
        return retry
    }

    private fun isChallengeResponse(resp: okhttp3.Response): Boolean {
        if (resp.header("cf-mitigated")?.equals("challenge", ignoreCase = true) == true) return true
        val ct = resp.header("Content-Type").orEmpty().lowercase()
        if (!ct.contains("text/html")) return false
        return try {
            val pk = resp.body.source().peek()
            pk.request(2048)
            val head = pk.buffer.snapshot(minOf(2048L, pk.buffer.size).toInt()).utf8().lowercase()
            head.contains("just a moment") || head.contains("cf-browser-verification") ||
                head.contains("challenges.cloudflare.com") || head.contains("ddos-guard")
        } catch (_: Exception) {
            false
        }
    }

    /** The answer's first bytes are a playlist's tag (read without taking them from the body). */
    private fun startsLikePlaylist(body: okhttp3.ResponseBody): Boolean = try {
        val pk = body.source().peek()
        pk.request(7)
        pk.buffer.size >= 7 && pk.readUtf8(7) == "#EXTM3U"
    } catch (_: Exception) { false }

    /** An AES-128 piece: fetched whole, decrypted here, sent as plain MPEG-TS. */
    private fun relayDecrypted(out: OutputStream, method: String, upstream: String, keyUrl: String, ivHex: String, s: Session) {
        val key = keyFor(keyUrl, s)
        val plain = pieces.get(upstream) ?: run {
            val data = client.newCall(Request.Builder().url(upstream).headers(s.headers).build()).execute().use { r ->
                if (!r.isSuccessful) {
                    respond(out, r.code, r.message.ifEmpty { "Error" }, emptyList(), null)
                    return
                }
                r.body.bytes()
            }
            decryptAes128(data, key, pickIv(data, key, ivHex, upstream)).also {
                patchAacMainToLc(it)
                pieces.put(upstream, it)
            }
        }
        respond(
            out, 200, "OK",
            listOf("Content-Type" to "video/mp2t", "Content-Length" to plain.size.toString()),
            if (method == "HEAD") null else plain.inputStream(),
        )
    }

    private fun respond(out: OutputStream, code: Int, msg: String, headers: List<Pair<String, String>>, body: InputStream?) {
        val sb = StringBuilder("HTTP/1.1 $code $msg\r\n")
        headers.forEach { (k, v) -> sb.append(k).append(": ").append(v).append("\r\n") }
        sb.append("Connection: close\r\n\r\n")
        out.write(sb.toString().toByteArray())
        body?.copyTo(out, 64 * 1024)
        out.flush()
    }

    private fun readLine(input: InputStream): String? {
        val sb = StringBuilder()
        while (true) {
            val b = input.read()
            if (b < 0) return if (sb.isEmpty()) null else sb.toString()
            if (b == '\n'.code) return sb.toString().trimEnd('\r')
            sb.append(b.toChar())
            if (sb.length > 16_384) return null
        }
    }

    /** An AES-128 key line in force for the pieces that follow it. */
    data class Key(val url: String, val ivHex: String)

    companion object {
        private const val TAG = "HoloRelay"

        internal fun originOf(url: String): String? {
            val u = url.toHttpUrlOrNull() ?: return null
            val defaultPort = (u.scheme == "https" && u.port == 443) || (u.scheme == "http" && u.port == 80)
            return if (defaultPort) "${u.scheme}://${u.host}" else "${u.scheme}://${u.host}:${u.port}"
        }

        internal fun normalizeHeaders(headers: Map<String, String>): Headers {
            val b = Headers.Builder()
            var hasAccept = false
            var hasAcceptLang = false
            for ((k, rawV) in headers) {
                val v = if (k.equals("Origin", ignoreCase = true)) rawV.trimEnd('/') else rawV
                if (k.equals("Accept", ignoreCase = true)) hasAccept = true
                if (k.equals("Accept-Language", ignoreCase = true)) hasAcceptLang = true
                b.add(k, v)
            }
            if (!hasAccept) b.add("Accept", "*/*")
            if (!hasAcceptLang) b.add("Accept-Language", "en-US,en;q=0.9")
            return b.build()
        }

        internal fun fallbackHeadersFor403(upstream: String, current: Headers): Headers? {
            val referer = current["Referer"]?.takeIf { it.isNotBlank() }
            val origin = current["Origin"]?.takeIf { it.isNotBlank() }
            return when {
                referer != null && origin == null -> {
                    val refOrigin = originOf(referer) ?: return null
                    current.newBuilder().set("Origin", refOrigin).build()
                }
                referer == null && origin == null -> {
                    val selfOrigin = originOf(upstream) ?: return null
                    current.newBuilder()
                        .set("Referer", "$selfOrigin/")
                        .set("Origin", selfOrigin)
                        .build()
                }
                referer != null && origin != null -> {
                    current.newBuilder().removeAll("Origin").build()
                }
                else -> null
            }
        }

        /**
         * Whether [u] points at a stream playlist: it ends in ".m3u8", or it is an extension's
         * own local server (".../m3u8?url=...") carrying a playlist address inside.
         */
        fun isPlaylistAddress(u: String): Boolean {
            val path = u.substringBefore('?').substringBefore('#').lowercase()
            if (path.endsWith(".m3u8") || path.endsWith("/m3u8")) return true
            return u.substringAfter('?', "").split('&').any { pair ->
                val v = pair.substringAfter('=', "")
                val inner = try { java.net.URLDecoder.decode(v, "UTF-8") } catch (_: Exception) { v }
                inner.startsWith("http") && inner.substringBefore('?').lowercase().endsWith(".m3u8")
            }
        }
        private val URI_ATTR = Regex("URI=\"([^\"]+)\"")
        private val ATTR = Regex("([A-Z0-9-]+)=(\"[^\"]*\"|[^,]*)")

        /**
         * Android's AAC decoder refuses the rare "Main" profile some encoders write into
         * each ADTS frame header (AnimePahe's streams do). Main without its prediction
         * tool decodes like LC, so relabel the frames as LC in place. Walks the MPEG-TS
         * audio stream (PAT → PMT → ADTS PIDs) frame by frame. Returns frames changed.
         */
        fun patchAacMainToLc(ts: ByteArray): Int {
            if (ts.size < 188 || ts[0] != 0x47.toByte()) return 0
            fun u(i: Int) = ts[i].toInt() and 0xFF
            fun pid(o: Int) = ((u(o + 1) and 0x1F) shl 8) or u(o + 2)
            fun pusi(o: Int) = u(o + 1) and 0x40 != 0
            fun payloadStart(o: Int): Int {
                val afc = (u(o + 3) shr 4) and 3
                if (afc == 0 || afc == 2) return -1
                return if (afc == 3) o + 5 + u(o + 4) else o + 4
            }
            var pmtPid = -1
            val audio = HashSet<Int>()
            var o = 0
            while (o + 188 <= ts.size && !(pmtPid >= 0 && audio.isNotEmpty())) {
                if (u(o) == 0x47 && pusi(o)) {
                    val p = pid(o)
                    var ps = payloadStart(o)
                    if (ps in 0 until o + 188) {
                        ps += 1 + u(ps)
                        if (p == 0 && pmtPid < 0 && ps + 12 <= o + 188) {
                            pmtPid = ((u(ps + 10) and 0x1F) shl 8) or u(ps + 11)
                        } else if (p == pmtPid && ps + 12 <= o + 188) {
                            val secLen = ((u(ps + 1) and 0x0F) shl 8) or u(ps + 2)
                            val progInfo = ((u(ps + 10) and 0x0F) shl 8) or u(ps + 11)
                            var e = ps + 12 + progInfo
                            val end = minOf(ps + 3 + secLen - 4, o + 188)
                            while (e + 5 <= end) {
                                if (u(e) == 0x0F) audio += ((u(e + 1) and 0x1F) shl 8) or u(e + 2)
                                e += 5 + (((u(e + 3) and 0x0F) shl 8) or u(e + 4))
                            }
                        }
                    }
                }
                o += 188
            }
            var patched = 0
            for (ap in audio) {
                val offs = IntArray(ts.size / 188 * 184)
                var n = 0
                val pesStarts = ArrayList<Int>()
                o = 0
                while (o + 188 <= ts.size) {
                    if (u(o) == 0x47 && pid(o) == ap) {
                        val ps = payloadStart(o)
                        if (ps in 0 until o + 188) {
                            if (pusi(o)) pesStarts += n
                            for (i in ps until o + 188) offs[n++] = i
                        }
                    }
                    o += 188
                }
                pesStarts += n
                fun b(i: Int) = u(offs[i])
                for (k in 0 until pesStarts.size - 1) {
                    val start = pesStarts[k]
                    val stop = pesStarts[k + 1]
                    if (stop - start < 9 || b(start) != 0 || b(start + 1) != 0 || b(start + 2) != 1) continue
                    var f = start + 9 + b(start + 8)
                    while (f + 7 <= stop && b(f) == 0xFF && (b(f + 1) and 0xF6) == 0xF0) {
                        val b2 = b(f + 2)
                        if ((b2 shr 6) == 0) {
                            ts[offs[f + 2]] = ((b2 and 0x3F) or 0x40).toByte()
                            patched++
                        }
                        val len = ((b(f + 3) and 0x03) shl 11) or (b(f + 4) shl 3) or (b(f + 5) shr 5)
                        if (len < 7) break
                        f += len
                    }
                }
            }
            return patched
        }

        /**
         * The IV a piece was really encrypted with. The HLS rule is the piece's media
         * sequence number, but some hosts (AnimePahe's) use the number in the piece's
         * file name and leave gaps in the list, so every piece after a gap would come
         * out with a broken first packet. The standard IV is tried first, then each
         * number in the file name; the one whose first packet is a PAT with a valid
         * checksum wins. If none checks out, the standard IV is kept.
         */
        fun pickIv(data: ByteArray, key: ByteArray, ivHex: String, pieceUrl: String): String {
            if (data.size < 192) return ivHex
            val name = pieceUrl.substringBefore('?').substringAfterLast('/')
            val candidates = (listOf(ivHex) + Regex("\\d+").findAll(name).map { it.value.toLong().toString(16) }).distinct()
            if (candidates.size == 1) return ivHex
            for (c in candidates) {
                val head = try {
                    val cipher = javax.crypto.Cipher.getInstance("AES/CBC/NoPadding")
                    cipher.init(javax.crypto.Cipher.DECRYPT_MODE, javax.crypto.spec.SecretKeySpec(key, "AES"), javax.crypto.spec.IvParameterSpec(ivBytes(c)))
                    cipher.doFinal(data, 0, 192)
                } catch (_: Exception) { continue }
                if (validPat(head)) return c
            }
            return ivHex
        }

        private fun ivBytes(ivHex: String): ByteArray {
            val hex = ivHex.removePrefix("0x").removePrefix("0X").padStart(32, '0').takeLast(32)
            return ByteArray(16) { i -> hex.substring(i * 2, i * 2 + 2).toInt(16).toByte() }
        }

        /** The first TS packet is a PAT whose CRC-32 checks out. */
        internal fun validPat(p: ByteArray): Boolean {
            fun u(i: Int) = p[i].toInt() and 0xFF
            if (p.size < 188 || u(0) != 0x47 || (u(1) and 0x40) == 0) return false
            if ((((u(1) and 0x1F) shl 8) or u(2)) != 0) return false
            val afc = (u(3) shr 4) and 3
            if (afc == 0 || afc == 2) return false
            var ps = if (afc == 3) 5 + u(4) else 4
            if (ps >= 188) return false
            ps += 1 + u(ps)
            if (ps + 3 > 188 || u(ps) != 0) return false
            val end = ps + 3 + (((u(ps + 1) and 0x0F) shl 8) or u(ps + 2))
            if (end > 188 || end - ps < 12) return false
            var crc = -1
            for (i in ps until end) {
                crc = crc xor (u(i) shl 24)
                repeat(8) { crc = if (crc < 0) (crc shl 1) xor 0x04C11DB7 else crc shl 1 }
            }
            return crc == 0
        }

        fun decryptAes128(data: ByteArray, key: ByteArray, ivHex: String): ByteArray {
            val iv = ivBytes(ivHex)
            val c = javax.crypto.Cipher.getInstance("AES/CBC/PKCS5Padding")
            c.init(javax.crypto.Cipher.DECRYPT_MODE, javax.crypto.spec.SecretKeySpec(key, "AES"), javax.crypto.spec.IvParameterSpec(iv))
            return c.doFinal(data)
        }

        /**
         * Points every address in an HLS playlist (pieces, keys, maps, variants) at [proxied].
         * AES-128 key lines are taken out and each piece they cover is handed the key
         * and its IV (the line's IV, else the piece's sequence number), so the relay
         * decrypts and the player gets plain pieces.
         */
        fun rewritePlaylist(text: String, base: String, onPiece: (String, Key?) -> Unit = { _, _ -> }, proxied: (String, Key?) -> String): String {
            val baseUrl = base.toHttpUrlOrNull()
            fun abs(u: String): String = baseUrl?.resolve(u)?.toString() ?: u
            var seq = 0L
            var keyUri: String? = null
            var keyIv: String? = null
            val out = StringBuilder()
            for (raw in text.lineSequence()) {
                val line = raw.trimEnd('\r')
                when {
                    line.startsWith("#EXT-X-MEDIA-SEQUENCE:") -> {
                        seq = line.substringAfter(':').trim().toLongOrNull() ?: 0L
                        out.append(line)
                    }
                    line.startsWith("#EXT-X-KEY:") -> {
                        val attrs = ATTR.findAll(line.substringAfter(':')).associate { it.groupValues[1] to it.groupValues[2].trim('"') }
                        if (attrs["METHOD"].equals("AES-128", true) && attrs["URI"] != null) {
                            keyUri = abs(attrs["URI"]!!)
                            keyIv = attrs["IV"]
                            continue // the relay decrypts; the player must not
                        }
                        keyUri = null
                        keyIv = null
                        out.append(URI_ATTR.replace(line) { m -> "URI=\"${proxied(abs(m.groupValues[1]), null)}\"" })
                    }
                    line.isBlank() -> out.append(line)
                    line.startsWith("#") -> out.append(URI_ATTR.replace(line) { m -> "URI=\"${proxied(abs(m.groupValues[1]), null)}\"" })
                    else -> {
                        val k = keyUri?.let { Key(it, keyIv ?: seq.toString(16)) }
                        onPiece(abs(line.trim()), k)
                        out.append(proxied(abs(line.trim()), k))
                        seq++
                    }
                }
                out.append('\n')
            }
            return out.toString()
        }
    }
}
