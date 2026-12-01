package dev.mangareader.app

import android.util.Log
import okhttp3.Headers
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile

/**
 * Saves one anime episode for offline viewing into
 * `downloads/s{source}/m{anime}/c{episode}/`: `video.mp4` (a plain file, or joined HLS
 * pieces with an init piece) or `video.ts` (joined, decrypted HLS pieces), its subtitle
 * files, and `episode.json` describing them. Work happens in `c{episode}.part/`, kept
 * after a failure so the next try carries on where this one stopped.
 *
 * The extension calls come in as functions so this class needs nothing but the network.
 */
class EpisodeDownloader(
    private val client: OkHttpClient,
    private val fetchVideos: (Long, String) -> Pair<String, String>,
    private val loadHoster: (String) -> Pair<String, String>,
    private val resolveVideo: (String) -> Pair<String, String>,
) {
    data class Candidate(val title: String, val url: String, val preferred: Boolean, val token: String = "")
    data class Piece(val url: String, val key: StreamProxy.Key?)
    data class MediaPlaylist(val map: String?, val pieces: List<Piece>)

    private class Chosen(val title: String, val url: String, val headers: Headers, val subtitles: List<Pair<String, String>>)

    fun download(
        sourceId: Long,
        mangaId: Long,
        chapterId: Long,
        episodeUrl: String,
        quality: String,
        root: File,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int, Int) -> Unit,
    ): Pair<String, String> {
        val finalDir = File(root, "s$sourceId/m$mangaId/c$chapterId")
        val partDir = File(finalDir.parentFile, "c$chapterId.part")
        cancelled = isCancelled
        return try {
            val chosen = choose(sourceId, episodeUrl, quality) ?: return Pair("", "No downloadable video for this episode")
            checkCancelled()
            partDir.mkdirs()
            val video = if (looksHls(chosen.title, chosen.url)) {
                downloadHls(chosen, partDir, onProgress)
            } else {
                downloadFile(chosen, partDir, onProgress) ?: downloadHls(chosen, partDir, onProgress)
            }
            val subs = JSONArray()
            chosen.subtitles.forEachIndexed { i, (url, lang) ->
                try {
                    val text = client.newCall(Request.Builder().url(url).headers(chosen.headers).build()).execute().use { r ->
                        if (!r.isSuccessful) throw IOException("HTTP ${r.code}")
                        r.body.string()
                    }
                    val name = "sub$i.${subtitleExt(url, text)}"
                    File(partDir, name).writeText(text)
                    subs.put(JSONObject().put("file", name).put("lang", lang))
                } catch (e: Exception) {
                    Log.w(TAG, "subtitle $lang not saved: ${e.message}")
                }
            }
            File(partDir, "episode.json").writeText(
                JSONObject().put("video", video).put("title", chosen.title).put("subtitles", subs).toString()
            )
            File(partDir, STATE).delete()
            if (finalDir.exists()) finalDir.deleteRecursively()
            if (!partDir.renameTo(finalDir)) {
                partDir.copyRecursively(finalDir, overwrite = true)
                partDir.deleteRecursively()
            }
            Pair(finalDir.absolutePath, "")
        } catch (t: Throwable) {
            if (t is DownloadCancelled) {
                // Cancelled on purpose: nothing to resume later.
                partDir.deleteRecursively()
                return Pair("", "Cancelled")
            }
            Log.e(TAG, "episode $chapterId failed", t)
            Pair("", t.message ?: t.javaClass.simpleName)
        }
    }

    /** The running download's cancel check (one download at a time per downloader). */
    @Volatile private var cancelled: () -> Boolean = { false }

    private fun checkCancelled() {
        if (cancelled()) throw DownloadCancelled()
    }

    /** Lists the episode's videos and resolves them in [downloadOrder] until a plain file turns up. */
    private fun choose(sourceId: Long, episodeUrl: String, quality: String): Chosen? {
        val (json, err) = fetchVideos(sourceId, episodeUrl)
        val servers = JSONArray(json)
        if (servers.length() == 0 && err.isNotEmpty()) throw IOException(err)
        val cands = ArrayList<Candidate>()
        fun addVideos(arr: JSONArray) {
            for (i in 0 until arr.length()) {
                val v = arr.getJSONObject(i)
                cands += Candidate(v.optString("title"), v.optString("url"), v.optBoolean("preferred"), v.optString("token"))
            }
        }
        val lazy = ArrayList<String>()
        for (i in 0 until servers.length()) {
            val s = servers.getJSONObject(i)
            if (s.optBoolean("lazy")) lazy += s.optString("token") else addVideos(s.getJSONArray("videos"))
        }
        if (cands.isEmpty()) {
            for (tok in lazy) {
                val (vj, _) = loadHoster(tok)
                addVideos(JSONArray(vj))
            }
        }
        var fallback: Chosen? = null
        for (i in downloadOrder(cands, quality)) {
            val (vj, e) = resolveVideo(cands[i].token)
            if (e.isNotEmpty()) continue
            val v = JSONObject(vj)
            val url = v.optString("url")
            if (url.isEmpty()) continue
            val hb = Headers.Builder()
            v.optJSONObject("headers")?.let { h -> h.keys().forEach { k -> hb.add(k, h.getString(k)) } }
            val subs = ArrayList<Pair<String, String>>()
            v.optJSONArray("subtitles")?.let { a ->
                for (j in 0 until a.length()) a.getJSONObject(j).let { subs += it.optString("url") to it.optString("lang") }
            }
            val c = Chosen(v.optString("title"), url, hb.build(), subs.filter { it.first.isNotEmpty() })
            if (!looksHls(c.title, c.url)) return c
            if (fallback == null) fallback = c
        }
        return fallback
    }

    /**
     * A plain file, resumed from what an earlier try left. Returns null when the address
     * turns out to be a playlist after all.
     */
    private fun downloadFile(c: Chosen, dir: File, onProgress: (Int, Int) -> Unit): String? {
        val out = File(dir, "video.mp4")
        val state = File(dir, STATE)
        var expected = state.takeIf { it.exists() }?.readText()?.toLongOrNull() ?: -1L
        if (expected < 0) out.delete()
        var tries = 0
        while (true) {
            val have = out.length()
            if (expected > 0 && have >= expected) break
            val req = Request.Builder().url(c.url).headers(c.headers).apply { if (have > 0) header("Range", "bytes=$have-") }.build()
            try {
                client.newCall(req).execute().use { r ->
                    if (!r.isSuccessful) throw IOException("HTTP ${r.code}")
                    if (r.header("Content-Type").orEmpty().contains("mpegurl", true)) return null
                    val resumed = r.code == 206 && have > 0
                    val total = if (resumed) {
                        r.header("Content-Range")?.substringAfter('/')?.toLongOrNull() ?: -1L
                    } else {
                        r.body.contentLength()
                    }
                    if (expected > 0 && total > 0 && total != expected) {
                        // A different file than last time: start over.
                        out.delete(); expected = -1; state.delete()
                        return@use
                    }
                    if (total > 0) { expected = total; state.writeText(total.toString()) }
                    RandomAccessFile(out, "rw").use { raf ->
                        if (!resumed) raf.setLength(0)
                        raf.seek(if (resumed) have else 0)
                        val buf = ByteArray(256 * 1024)
                        val input = r.body.byteStream()
                        var written = raf.filePointer
                        var first = !resumed
                        var lastReport = 0L
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            checkCancelled()
                            if (first) {
                                first = false
                                if (String(buf, 0, minOf(n, 7)) == "#EXTM3U") return null
                            }
                            raf.write(buf, 0, n)
                            written += n
                            if (written - lastReport >= 1L shl 20) {
                                lastReport = written
                                onProgress((written / 1024).toInt(), (expected.coerceAtLeast(0) / 1024).toInt())
                            }
                        }
                    }
                    if (expected <= 0) expected = out.length()
                }
            } catch (e: IOException) {
                if (++tries >= 5) throw e
                Log.w(TAG, "video interrupted at ${out.length()}, retrying: ${e.message}")
            }
        }
        onProgress((out.length() / 1024).toInt(), (out.length() / 1024).toInt())
        return out.name
    }

    /** Every piece of an HLS stream, decrypted and joined in order. */
    private fun downloadHls(c: Chosen, dir: File, onProgress: (Int, Int) -> Unit): String {
        var (text, base) = fetchText(c.url, c.headers)
        hlsVariant(text, base)?.let { v -> fetchText(v, c.headers).let { text = it.first; base = it.second } }
        val pl = hlsPieces(text, base)
        if (pl.pieces.isEmpty()) throw IOException("The stream has no pieces")
        val name = if (pl.map != null) "video.mp4" else "video.ts"
        val out = File(dir, name)
        val state = File(dir, STATE)
        // Resume: "pieces done,bytes,piece count" from the last try at this same stream.
        val saved = state.takeIf { it.exists() }?.readText()?.split(',')?.mapNotNull { it.toLongOrNull() }
        var start = 0
        var bytes = 0L
        if (saved != null && saved.size == 3 && saved[2] == pl.pieces.size.toLong() && out.length() >= saved[1]) {
            start = saved[0].toInt()
            bytes = saved[1]
        }
        val keys = java.util.concurrent.ConcurrentHashMap<String, ByteArray>()
        RandomAccessFile(out, "rw").use { raf ->
            raf.setLength(bytes)
            raf.seek(bytes)
            if (start == 0 && pl.map != null) {
                val init = fetchBytes(pl.map, c.headers)
                raf.write(init)
                bytes += init.size
            }
            fetchInOrder(start, pl.pieces.size, PIECES_AT_ONCE,
                fetch = { i ->
                    checkCancelled()
                    val p = pl.pieces[i]
                    var data = fetchBytes(p.url, c.headers)
                    p.key?.let { k ->
                        val key = keys.getOrPut(k.url) { fetchBytes(k.url, c.headers) }
                        data = StreamProxy.decryptAes128(data, key, StreamProxy.pickIv(data, key, k.ivHex, p.url))
                    }
                    if (pl.map == null) StreamProxy.patchAacMainToLc(data)
                    data
                },
                write = { i, data ->
                    checkCancelled()
                    raf.write(data)
                    bytes += data.size
                    state.writeText("${i + 1},$bytes,${pl.pieces.size}")
                    // A guess from the pieces so far, sent negative so it is not shown as a size.
                    val est = bytes / (i + 1) * pl.pieces.size
                    onProgress((bytes / 1024).toInt(), -(est / 1024).toInt().coerceAtLeast(1))
                })
        }
        return name
    }

    private fun fetchText(url: String, headers: Headers): Pair<String, String> {
        var last: IOException? = null
        repeat(3) {
            try {
                return client.newCall(Request.Builder().url(url).headers(headers).build()).execute().use { r ->
                    if (!r.isSuccessful) throw IOException("HTTP ${r.code}")
                    r.body.string() to r.request.url.toString()
                }
            } catch (e: IOException) { last = e }
        }
        throw last ?: IOException("failed")
    }

    private fun fetchBytes(url: String, headers: Headers): ByteArray {
        var last: IOException? = null
        repeat(4) {
            try {
                return client.newCall(Request.Builder().url(url).headers(headers).build()).execute().use { r ->
                    if (!r.isSuccessful) throw IOException("HTTP ${r.code}")
                    r.body.bytes()
                }
            } catch (e: IOException) { last = e }
        }
        throw last ?: IOException("failed")
    }

    companion object {
        private const val TAG = "EpisodeDownloader"
        /** AnimePahe's host answers "too many requests" at four; two is safe and faster than one. */
        const val PIECES_AT_ONCE = 2

        /**
         * Runs [fetch] for pieces `start until count`, up to [parallel] at a time, and hands
         * each result to [write] strictly in order. The first failure stops everything.
         */
        fun fetchInOrder(start: Int, count: Int, parallel: Int, fetch: (Int) -> ByteArray, write: (Int, ByteArray) -> Unit) {
            val pool = java.util.concurrent.Executors.newFixedThreadPool(parallel.coerceAtLeast(1))
            try {
                val waiting = ArrayDeque<java.util.concurrent.Future<ByteArray>>()
                var next = start
                while (next < count && waiting.size < parallel) { val i = next++; waiting.add(pool.submit<ByteArray> { fetch(i) }) }
                for (i in start until count) {
                    val data = try {
                        waiting.removeFirst().get()
                    } catch (e: java.util.concurrent.ExecutionException) {
                        throw e.cause ?: e
                    }
                    if (next < count) { val j = next++; waiting.add(pool.submit<ByteArray> { fetch(j) }) }
                    write(i, data)
                }
            } finally {
                pool.shutdownNow()
            }
        }
        private const val STATE = "progress.txt"
        private val ATTR = Regex("([A-Z0-9-]+)=(\"[^\"]*\"|[^,]*)")

        private fun attrs(line: String): Map<String, String> =
            ATTR.findAll(line.substringAfter(':')).associate { it.groupValues[1] to it.groupValues[2].trim('"') }

        fun looksHls(title: String, url: String): Boolean =
            url.substringBefore('?').lowercase().endsWith(".m3u8") || title.contains("HLS", ignoreCase = true)

        /**
         * The order to try an episode's videos: those matching the quality setting first,
         * then plain files before streams, then the extension's preferred one, then its order.
         */
        fun downloadOrder(videos: List<Candidate>, quality: String): List<Int> {
            val q = quality.trim().lowercase()
            fun matches(v: Candidate) = q.isNotEmpty() && v.title.lowercase().contains(q)
            return videos.indices.sortedWith(
                compareBy<Int>({ if (matches(videos[it])) 0 else 1 }, { if (looksHls(videos[it].title, videos[it].url)) 1 else 0 }, { if (videos[it].preferred) 0 else 1 })
            )
        }

        /** The highest-bandwidth stream of a master playlist, or null for a media playlist. */
        fun hlsVariant(text: String, base: String): String? {
            val baseUrl = base.toHttpUrlOrNull()
            var best: String? = null
            var bestBw = -1L
            val lines = text.lines().map { it.trim() }
            for ((i, line) in lines.withIndex()) {
                if (!line.startsWith("#EXT-X-STREAM-INF:")) continue
                val bw = attrs(line)["BANDWIDTH"]?.toLongOrNull() ?: 0L
                val uri = lines.drop(i + 1).firstOrNull { it.isNotEmpty() && !it.startsWith("#") } ?: continue
                if (bw > bestBw) {
                    bestBw = bw
                    best = baseUrl?.resolve(uri)?.toString() ?: uri
                }
            }
            return best
        }

        /** The pieces of a media playlist, each with its AES-128 key and IV (the sequence number when the key line has none). */
        fun hlsPieces(text: String, base: String): MediaPlaylist {
            val baseUrl = base.toHttpUrlOrNull()
            fun abs(u: String) = baseUrl?.resolve(u)?.toString() ?: u
            var seq = 0L
            var key: Pair<String, String?>? = null
            var map: String? = null
            val pieces = ArrayList<Piece>()
            for (raw in text.lineSequence()) {
                val line = raw.trim()
                when {
                    line.startsWith("#EXT-X-MEDIA-SEQUENCE:") -> seq = line.substringAfter(':').trim().toLongOrNull() ?: 0L
                    line.startsWith("#EXT-X-KEY:") -> {
                        val a = attrs(line)
                        key = if (a["METHOD"].equals("AES-128", true) && a["URI"] != null) abs(a["URI"]!!) to a["IV"] else null
                    }
                    line.startsWith("#EXT-X-MAP:") -> attrs(line)["URI"]?.let { map = abs(it) }
                    line.isEmpty() || line.startsWith("#") -> {}
                    else -> {
                        pieces += Piece(abs(line), key?.let { StreamProxy.Key(it.first, it.second ?: seq.toString(16)) })
                        seq++
                    }
                }
            }
            return MediaPlaylist(map, pieces)
        }

        fun subtitleExt(url: String, text: String): String {
            val ext = url.substringBefore('?').substringAfterLast('/').substringAfterLast('.', "").lowercase()
            if (ext in setOf("vtt", "ass", "ssa", "srt")) return ext
            val head = text.trimStart('﻿', ' ', '\n', '\r')
            return when {
                head.startsWith("WEBVTT") -> "vtt"
                head.startsWith("[Script Info]") -> "ass"
                else -> "srt"
            }
        }
    }
}
