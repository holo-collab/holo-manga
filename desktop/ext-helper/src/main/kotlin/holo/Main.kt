package holo

import android.content.Context
import android.app.Application
import androidx.preference.PreferenceScreen
import eu.kanade.tachiyomi.animesource.AnimeCatalogueSource
import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.AnimeSourceFactory
import eu.kanade.tachiyomi.animesource.ConfigurableAnimeSource
import eu.kanade.tachiyomi.animesource.model.Hoster
import eu.kanade.tachiyomi.animesource.model.Hoster.Companion.toHosterList
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.animesource.model.SEpisode
import eu.kanade.tachiyomi.animesource.model.Video
import eu.kanade.tachiyomi.animesource.online.AnimeHttpSource
import eu.kanade.tachiyomi.network.JavaScriptEngine
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.ConfigurableSource
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.SourceFactory
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.online.HttpSource
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.protobuf.ProtoBuf
import org.json.JSONArray
import org.json.JSONObject
import dev.mangareader.app.ExtensionCalls
import dev.mangareader.app.titleOrEmpty
import dev.mangareader.app.urlOrEmpty
import dev.mangareader.app.TrackerGateCore
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.InjektModule
import uy.kohesive.injekt.api.InjektRegistrar
import uy.kohesive.injekt.api.addSingleton
import java.io.File
import java.net.URI
import java.net.URLClassLoader
import java.nio.file.FileSystems
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

/** Everything the helper knows about one loaded source. */
internal class Loaded(val manga: Source?, val anime: AnimeSource?, val pkg: String, val nsfw: Boolean)

private val sources = ConcurrentHashMap<Long, Loaded>()
private val videos = ConcurrentHashMap<String, Video>()
private val lazyHosters = ConcurrentHashMap<String, Pair<Long, Hoster>>()
private val network by lazy { NetworkHelper(Host.APP) }

/** The phone's stream relay: players fetch through it with the extension's connection and headers. */
private val streams by lazy { dev.mangareader.app.StreamProxy(network.client, File(Context.dataDir(), "readahead")) }

/**
 * A local address a player can open for [url]: every request (playlist, pieces, keys)
 * goes out through the extension's connection with [headers]. Some video servers refuse
 * other programs' connections. One video at a time, as on the phone.
 */
internal fun relay(url: String, headers: Map<String, String>): String = streams.register(url, headers)

/** The picture and its separate sound playlists, opened together as one playback: {"url", "audio": [...]}. */
internal fun relayGroup(url: String, audio: List<String>, headers: Map<String, String>): JSONObject {
    val g = streams.prepareGroup(url, audio, headers)
    return JSONObject().put("url", g.picture.target).put("audio", org.json.JSONArray(g.sound.map { it.target }))
}

@OptIn(ExperimentalSerializationApi::class)
private fun setUp() {
    val app: Application = Host.APP
    val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
    }
    Injekt.importModule(object : InjektModule {
        override fun InjektRegistrar.registerInjectables() {
            addSingleton<Application>(app)
            addSingleton<Context>(app)
            addSingleton<NetworkHelper>(network)
            addSingleton<JavaScriptEngine>(JavaScriptEngine(app))
            addSingleton<Json>(json)
            addSingleton<ProtoBuf>(ProtoBuf { })
        }
    })
}

fun main() {
    setUp()
    val pool = Executors.newCachedThreadPool()
    Host.send(JSONObject().put("event", "ready").put("converter", CONVERTER_VERSION))
    val input = System.`in`.bufferedReader()
    while (true) {
        val line = input.readLine() ?: break
        if (line.isBlank()) continue
        val msg = try {
            JSONObject(line)
        } catch (e: Exception) {
            System.err.println("E/Main: not JSON: ${line.take(200)}")
            continue
        }
        if (msg.has("reply")) {
            Host.reply(msg)
            continue
        }
        pool.execute {
            val id = msg.opt("id")
            val answer = try {
                JSONObject().put("id", id).put("ok", handle(msg))
            } catch (t: Throwable) {
                System.err.println("E/Main: ${msg.optString("op")} failed: $t")
                t.printStackTrace()
                JSONObject().put("id", id).put("err", t.message ?: t.javaClass.simpleName)
            }
            Host.send(answer)
        }
    }
    // The app closed our input: it has quit or restarted us.
    Runtime.getRuntime().halt(0)
}

private fun handle(m: JSONObject): Any = when (val op = m.getString("op")) {
    "convert" -> convert(File(m.getString("apk")), File(m.getString("jar")))
    "load" -> load(m)
    "feed" -> feed(m.getLong("source"), m.getString("kind"), m.optInt("page", 1), m.optString("query"), m.optString("filters"))
    "filters" -> filters(m.getLong("source"))
    "details" -> details(m.getLong("source"), m.getString("url"), memoFrom(m), m.optString("title", ""))
    "chapters" -> chapters(m.getLong("source"), m.getString("url"), memoFrom(m), m.optString("title", ""))
    "pages" -> pages(m.getLong("source"), m.getString("url"), memoFrom(m))
    "image" -> image(m.getLong("source"), m.getJSONObject("page"), File(m.getString("out")))
    "cover" -> cover(m.getLong("source"), m.getString("url"), File(m.getString("out")))
    "videos" -> videoServers(m.getLong("source"), m.getString("url"), memoFrom(m))
    "hoster" -> loadHoster(m.getString("token"))
    "resolve" -> resolve(m.getString("token"))
    "episode" -> downloadEpisode(m)
    "cancel_episode" -> episodeStops[m.getLong("chapter")]?.set(true) ?: false
    "relay" -> relay(m.getString("url"), m.optJSONObject("headers")?.let { h -> h.keySet().associateWith { h.getString(it) } } ?: emptyMap())
    "relay_group" -> relayGroup(
        m.getString("url"),
        m.optJSONArray("audio")?.let { a -> (0 until a.length()).map { a.getString(it) } } ?: emptyList(),
        m.optJSONObject("headers")?.let { h -> h.keySet().associateWith { h.getString(it) } } ?: emptyMap(),
    )
    "settings" -> settingsScreen(m.getLong("source")).describeAll()
    "track_request" -> JSONObject(trackRequest((sources[m.getLong("source")]?.manga as? HttpSource)?.client, m))
    "track_setting" -> trackSetting(sources[m.getLong("source")]?.let { l -> { k: String -> Host.APP.getSharedPreferences(TrackerGateCore.prefsName(m.getLong("source")), Context.MODE_PRIVATE).getString(k, null) } }, m)
    "set" -> settingsScreen(m.getLong("source")).change(m.getString("key"), fromJson(m.get("value")))
    else -> throw IllegalArgumentException("Unknown request $op")
}

/** Episode downloads running now, by chapter id, with their stop switches. */
private val episodeStops = java.util.concurrent.ConcurrentHashMap<Long, java.util.concurrent.atomic.AtomicBoolean>()

/**
 * Saves an episode for offline viewing with the phone's downloader, into the same folder
 * layout. Progress goes out as `episode_progress` events. Answers {dir, err}.
 */
private fun downloadEpisode(m: JSONObject): JSONObject {
    val chapter = m.getLong("chapter")
    val stop = java.util.concurrent.atomic.AtomicBoolean(false)
    episodeStops[chapter] = stop
    try {
        val memo = memoFrom(m)
        fun <T> answer(f: () -> T): Pair<String, String> =
            try { f().toString() to "" } catch (t: Throwable) { "" to (t.message ?: t.javaClass.simpleName) }
        val downloader = dev.mangareader.app.EpisodeDownloader(
            network.client,
            { source, url -> answer { videoServers(source, url, memo) }.let { (j, e) -> (j.ifEmpty { "[]" }) to e } },
            { token -> answer { loadHoster(token) }.let { (j, e) -> (j.ifEmpty { "[]" }) to e } },
            { token -> answer { resolve(token) } },
        )
        val (dir, err) = downloader.download(
            m.getLong("source"), m.getLong("manga"), chapter, m.getString("url"), m.optString("quality"),
            File(m.getString("root")), { stop.get() },
        ) { done, total ->
            Host.send(JSONObject().put("event", "episode_progress").put("chapter", chapter).put("done", done).put("total", total))
        }
        return JSONObject().put("dir", dir).put("err", err)
    } finally {
        episodeStops.remove(chapter)
    }
}

/** Loads the classes the extension's manifest names, and lists the sources they make. */
private fun load(m: JSONObject): JSONArray {
    val pkg = m.getString("pkg")
    val nsfw = m.optBoolean("nsfw")
    val loader = URLClassLoader(arrayOf(File(m.getString("jar")).toURI().toURL()), Host::class.java.classLoader)
    val out = JSONArray()
    val classes = m.getJSONArray("classes")
    for (i in 0 until classes.length()) {
        val raw = classes.getString(i)
        val name = if (raw.startsWith(".")) pkg + raw else raw
        val made = when (val obj = Class.forName(name, false, loader).getDeclaredConstructor().newInstance()) {
            is SourceFactory -> obj.createSources().map { Loaded(it, null, pkg, nsfw) }
            is Source -> listOf(Loaded(obj, null, pkg, nsfw))
            is AnimeSourceFactory -> obj.createSources().map { Loaded(null, it, pkg, nsfw) }
            is AnimeSource -> listOf(Loaded(null, obj, pkg, nsfw))
            else -> throw IllegalStateException("$name is not a source")
        }
        for (l in made) {
            val id = l.manga?.id ?: l.anime!!.id
            sources[id] = l
            if (l.manga is ConfigurableSource) {
                runCatching { LanguageDefaults.apply(Host.APP.getSharedPreferences("source_$id", Context.MODE_PRIVATE), l.manga.lang) }
            }
            out.put(JSONObject().apply {
                put("id", id)
                put("name", l.manga?.name ?: l.anime!!.name)
                put("lang", l.manga?.lang ?: l.anime!!.lang)
                put("anime", l.anime != null)
                put("settings", l.manga is ConfigurableSource || l.anime is ConfigurableAnimeSource)
                put("latest", (l.manga as? CatalogueSource)?.supportsLatest ?: (l.anime as? AnimeCatalogueSource)?.supportsLatest ?: false)
                put("site", (l.manga as? HttpSource)?.baseUrl ?: (l.anime as? AnimeHttpSource)?.baseUrl ?: "")
            })
        }
    }
    return out
}

private fun source(id: Long): Loaded = sources[id] ?: throw IllegalArgumentException("Source $id is not loaded")

private fun feed(id: Long, kind: String, page: Int, query: String, filtersJson: String): JSONObject = runBlocking {
    val l = source(id)
    l.anime?.let { a ->
        val cat = a as? AnimeCatalogueSource ?: error("This source can't be browsed")
        val p = when (kind) {
            "popular" -> cat.getPopularAnime(page)
            "latest" -> cat.getLatestUpdates(page)
            else -> {
                val filters = cat.getFilterList()
                if (filtersJson.isNotEmpty()) dev.mangareader.app.SourceFilters.animeApply(filters, filtersJson)
                cat.getSearchAnime(page, query, filters)
            }
        }
        return@runBlocking JSONObject().put("items", JSONArray(p.animes.map { animeJson(it) })).put("more", p.hasNextPage)
    }
    val cat = l.manga as? CatalogueSource ?: error("This source can't be browsed")
    val p = when (kind) {
        "popular" -> cat.getPopularManga(page)
        "latest" -> cat.getLatestUpdates(page)
        else -> {
            val filters = cat.getFilterList()
            if (filtersJson.isNotEmpty()) dev.mangareader.app.SourceFilters.apply(filters, filtersJson)
            cat.getSearchManga(page, query, filters)
        }
    }
    JSONObject().put("items", JSONArray(p.mangas.map { mangaJson(it) })).put("more", p.hasNextPage)
}

/** The source's search filters, as the list the app draws (see SourceFilters). */
private fun filters(id: Long): JSONArray {
    val l = source(id)
    l.anime?.let { a -> return JSONArray(dev.mangareader.app.SourceFilters.animeToJson((a as? AnimeCatalogueSource)?.getFilterList() ?: return JSONArray())) }
    return JSONArray(dev.mangareader.app.SourceFilters.toJson((l.manga as? CatalogueSource)?.getFilterList() ?: return JSONArray()))
}

/** Extensions refuse two requests for the same manga at once, so they wait their turn. */
private val mangaLocks = ConcurrentHashMap<String, Any>()

private fun <T> oneAtATime(id: Long, url: String, work: () -> T): T =
    synchronized(mangaLocks.computeIfAbsent("$id|$url") { Any() }) { work() }

private fun details(id: Long, url: String, memo: JsonObject, title: String = ""): JSONObject = oneAtATime(id, url) { detailsNow(id, url, memo, title) }

private fun chapters(id: Long, url: String, memo: JsonObject, title: String = ""): JSONArray = oneAtATime(id, url) { chaptersNow(id, url, memo, title) }

private fun detailsNow(id: Long, url: String, memo: JsonObject, title: String = ""): JSONObject = detailsOf(source(id), url, memo, title)

internal fun detailsOf(l: Loaded, url: String, memo: JsonObject, title: String = ""): JSONObject = runBlocking {
    l.anime?.let { a ->
        return@runBlocking animeJson(ExtensionCalls.animeDetails(a, url, memo, title))
    }
    mangaJson(ExtensionCalls.mangaDetails(l.manga!!, url, memo, title))
}

private fun chaptersNow(id: Long, url: String, memo: JsonObject, title: String = ""): JSONArray =
    chaptersOf(source(id), url, memo, title)

internal fun chaptersOf(l: Loaded, url: String, memo: JsonObject, title: String = ""): JSONArray = runBlocking {
    l.anime?.let { a ->
        val list = a.getEpisodeList(SAnime.create().apply { this.url = url; this.title = title; this.memo = memo })
        return@runBlocking JSONArray(list.map { e ->
            JSONObject().put("url", e.url).put("name", e.name).put("number", e.episode_number.toDouble())
                .put("scanlator", e.scanlator ?: "").put("date", e.date_upload).putOpt("memo", memoJson(e.memo))
        })
    }
    val list = l.manga!!.getMangaUpdate(SManga.create().apply { this.url = url; this.title = title; this.memo = memo }, emptyList(), fetchDetails = false, fetchChapters = true).chapters
    JSONArray(list.map { c ->
        JSONObject().put("url", c.url).put("name", c.name).put("number", c.chapter_number.toDouble())
            .put("scanlator", c.scanlator ?: "").put("date", c.date_upload).putOpt("memo", memoJson(c.memo))
    })
}

private fun pages(id: Long, url: String, memo: JsonObject): JSONArray = runBlocking {
    val list = source(id).manga!!.getPageList(SChapter.create().apply { this.url = url; name = ""; this.memo = memo })
    JSONArray(list.map { p -> JSONObject().put("index", p.index).put("url", p.url).put("image_url", p.imageUrl ?: "") })
}

/** Downloads one page through the extension (its headers, cookies and unscrambling) into [out]. */
private fun image(id: Long, page: JSONObject, out: File): JSONObject = dev.mangareader.app.ExtensionCalls.pageOperation {
    val http = source(id).manga as? HttpSource ?: error("This source has no pages to download")
    val p = Page(page.getInt("index"), page.optString("url"), page.optString("image_url").ifEmpty { null })
    if (p.imageUrl.isNullOrEmpty()) p.imageUrl = http.getImageUrl(p)
    http.getImage(p).use { resp ->
        if (!resp.isSuccessful) error("The site answered HTTP ${resp.code}")
        out.parentFile?.mkdirs()
        kotlinx.coroutines.runInterruptible(kotlinx.coroutines.Dispatchers.IO) {
            out.outputStream().use { resp.body.byteStream().copyTo(it) }
        }
    }
    JSONObject().put("file", out.path).put("bytes", out.length()).put("image_url", p.imageUrl)
}

/** Downloads a cover with the source's own connection and headers, as the phone app does. */
private fun cover(id: Long, url: String, out: File): JSONObject {
    val l = sources[id]
    val http = l?.manga as? HttpSource
    val anime = l?.anime as? AnimeHttpSource
    val request = okhttp3.Request.Builder().url(url).apply { (http?.headers ?: anime?.headers)?.let { headers(it) } }.build()
    val client = http?.client ?: anime?.client ?: network.client
    client.newCall(request).execute().use { resp ->
        if (!resp.isSuccessful) error("The site answered HTTP ${resp.code}")
        out.parentFile?.mkdirs()
        out.outputStream().use { resp.body.byteStream().copyTo(it) }
    }
    return JSONObject().put("file", out.path).put("bytes", out.length())
}

/**
 * An episode's servers and their videos: `[{"name","lazy","token","videos":[...]}]`.
 * Older extensions that only list videos come back as one server named "".
 */
private fun videoServers(id: Long, url: String, memo: JsonObject): JSONArray = runBlocking {
    val src = source(id).anime ?: error("Not an anime source")
    val ep = SEpisode.create().apply { this.url = url; name = ""; this.memo = memo }
    val hosters = try {
        val h = src.getHosterList(ep)
        if (src is AnimeHttpSource) with(src) { h.sortHosters() } else h
    } catch (first: Throwable) {
        val vids = try {
            src.getVideoList(ep)
        } catch (second: Throwable) {
            throw if (second is UnsupportedOperationException) first else second
        }
        (if (src is AnimeHttpSource) with(src) { vids.sortVideos() } else vids).toHosterList()
    }
    JSONArray(hosters.mapIndexed { i, h ->
        val tok = "$id|$i"
        val list = h.videoList ?: if (h.lazy) null else try {
            src.getVideoList(h).let { if (src is AnimeHttpSource) with(src) { it.sortVideos() } else it }
        } catch (t: Throwable) {
            System.err.println("W/Main: server ${h.hosterName} failed: $t")
            emptyList()
        }
        if (list == null) lazyHosters[tok] = Pair(id, h)
        JSONObject().put("name", if (h.hosterName == Hoster.NO_HOSTER_LIST) "" else h.hosterName)
            .put("lazy", list == null).put("token", tok).put("videos", videosJson(tok, list ?: emptyList()))
    })
}

private fun loadHoster(token: String): JSONArray = runBlocking {
    val (id, h) = lazyHosters[token] ?: error("Server not found")
    val src = source(id).anime!!
    videosJson(token, src.getVideoList(h).let { if (src is AnimeHttpSource) with(src) { it.sortVideos() } else it })
}

private fun videosJson(tok: String, list: List<Video>): JSONArray = JSONArray(list.mapIndexed { i, v ->
    val t = "$tok|$i"
    videos[t] = v
    videoJson(v).put("token", t)
})

private fun videoJson(v: Video): JSONObject = JSONObject().apply {
    put("title", v.videoTitle)
    put("url", v.videoUrl.takeUnless { it == "null" } ?: "")
    put("resolution", v.resolution ?: 0)
    put("preferred", v.preferred)
    put("headers", JSONObject().apply { v.headers?.forEach { (k, value) -> put(k, value) } })
    put("subtitles", JSONArray(v.subtitleTracks.map { JSONObject().put("url", it.url).put("lang", it.lang) }))
    put("audio", JSONArray(v.audioTracks.map { JSONObject().put("url", it.url).put("lang", it.lang) }))
}

/** Makes a listed video playable and adds the User-Agent and cookies the player must send. */
private fun resolve(token: String): JSONObject = runBlocking {
    val v = videos[token] ?: error("Video expired, open the episode again")
    val src = source(token.substringBefore('|').toLong()).anime as? AnimeHttpSource ?: error("Source not found")
    var out = v
    if (!v.initialized || v.videoUrl.isBlank() || v.videoUrl == "null") out = src.resolveVideo(v) ?: v
    if (out.videoUrl.isBlank() || out.videoUrl == "null") {
        @Suppress("DEPRECATION")
        out = out.copy(videoUrl = src.getVideoUrl(out))
    }
    if (out.videoUrl.isBlank() || out.videoUrl == "null") error("The server gave no video address")
    videos[token] = out
    val json = videoJson(out).put("token", token)
    val headers = json.getJSONObject("headers")
    if (headers.keySet().none { it.equals("User-Agent", true) }) {
        headers.put("User-Agent", src.headers["User-Agent"] ?: network.defaultUserAgentProvider())
    }
    val cookie = android.webkit.CookieManager.getInstance().getCookie(out.videoUrl)
    if (!cookie.isNullOrBlank() && headers.keySet().none { it.equals("Cookie", true) }) headers.put("Cookie", cookie)
    json
}

/** The extension's settings, built fresh each time so they show what is saved now. */
private fun settingsScreen(id: Long): PreferenceScreen {
    val l = source(id)
    val prefs = Host.APP.getSharedPreferences("source_$id", Context.MODE_PRIVATE)
    val screen = PreferenceScreen(Host.APP, prefs)
    when {
        l.manga is ConfigurableSource -> (l.manga as ConfigurableSource).setupPreferenceScreen(screen)
        l.anime is ConfigurableAnimeSource -> (l.anime as ConfigurableAnimeSource).setupPreferenceScreen(screen)
        else -> error("This source has no settings")
    }
    return screen
}

private fun fromJson(v: Any): Any = when (v) {
    is JSONArray -> (0 until v.length()).map { v.getString(it) }.toSet()
    else -> v
}

internal fun mangaJson(m: SManga) = JSONObject().apply {
    put("url", m.urlOrEmpty())
    put("title", m.titleOrEmpty())
    put("author", m.author ?: "")
    put("artist", m.artist ?: "")
    put("description", m.description ?: "")
    put("genre", m.genre ?: "")
    put("status", m.status)
    put("thumbnail_url", m.thumbnail_url ?: "")
    putOpt("memo", memoJson(m.memo))
}

private fun animeJson(a: SAnime) = JSONObject().apply {
    put("url", a.urlOrEmpty())
    put("title", a.titleOrEmpty())
    put("author", a.author ?: "")
    put("description", a.description ?: "")
    put("genre", a.genre ?: "")
    put("status", a.status)
    put("thumbnail_url", a.thumbnail_url ?: "")
    putOpt("memo", memoJson(a.memo))
}
