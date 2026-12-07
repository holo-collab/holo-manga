package dev.mangareader.app

import android.content.Context
import org.json.JSONObject

/**
 * Sends the reserved sources and `tio|` tokens to the Torrentio add-on instead of the extension
 * host. The answers have the same `(json, err)` shapes as [ExtensionHost]. [start] starts the
 * add-on first if it is not running (null when it is not downloaded); [peek] only looks.
 */
class TorrentioRoute(
    private val start: () -> String?,
    private val metered: () -> Boolean,
    private val peek: () -> String? = start,
    private val whyNot: () -> String = { NEEDS },
) {
    companion object {
        const val NEEDS = "Needs Torrentio. Get it in Add-ons."
        const val OFF_ON_MOBILE = "Playing from torrents is off on mobile data. You can change it in Add-ons, Torrentio."
        private const val FIRST = 7_340_000_000L
        private const val LAST = 7_340_000_099L
        const val TOKEN = "tio|"
        const val NOT_ITS_OWN = "The add-on gave an address that is not its own, so it was not opened."

        /** How long the player waits on a read from the add-on (a part that has not arrived yet). */
        const val READ_LIMIT_MS = 120_000

        /** How long the player's step waits for the add-on's own answer (longer than the client waits). */
        const val VIDEOS_WAIT_S = 30L
        const val RESOLVE_WAIT_S = 110L

        /** The wait for a list of versions: the add-on's own, or the ordinary step for other sources. */
        fun videosWaitS(sourceId: Long, normal: Long) = if (ownsSource(sourceId)) VIDEOS_WAIT_S else normal

        /** The wait for a version's address: it may be looking for sharers for a minute and a half. */
        fun resolveWaitS(token: String, normal: Long) = if (token.startsWith(TOKEN)) RESOLVE_WAIT_S else normal

        @Volatile private var shared: TorrentioRoute? = null

        /** The app's route: starts the add-on on first use, never before. */
        fun of(context: Context): TorrentioRoute = shared ?: synchronized(this) {
            val ctx = context.applicationContext
            shared ?: TorrentioRoute(
                start = { TorrentioAddon.ensureStarted(ctx) },
                metered = { TorrentioAddon.metered(ctx) },
                peek = { TorrentioAddon.runningBase() },
                whyNot = { TorrentioAddon.lastError ?: NEEDS },
            ).also { shared = it }
        }

        fun ownsSource(sourceId: Long) = sourceId in FIRST..LAST
    }

    fun owns(sourceId: Long) = ownsSource(sourceId)

    fun ownsToken(token: String) = token.startsWith(TOKEN)

    /** An address of the add-on that is running now (it is played as it is, with no relay). */
    fun ownsUrl(url: String): Boolean {
        val b = peek() ?: return false
        return url.startsWith("$b/")
    }

    private inline fun <T> with(empty: T, block: (TorrentioClient) -> Pair<T, String>): Pair<T, String> {
        val base = start() ?: return empty to whyNot()
        if (wanted != null && sentTo != base) sendWanted(base)
        return block(TorrentioClient(base))
    }

    private fun <T> Result<String>.shape(empty: T, ok: (String) -> T): Pair<T, String> =
        fold({ ok(it) to "" }, { empty to (it.message ?: TorrentioClient.NOT_ANSWERING) })

    /** `feedKind` is the app's: 0 popular, 1 latest, 2 search. (json of the titles, more pages, error). */
    fun feed(sourceId: Long, feedKind: Int, query: String, page: Int): Triple<String, Boolean, String> {
        val kind = when (feedKind) { 0 -> "popular"; 1 -> "latest"; else -> "search" }
        val q = buildList {
            add("source" to sourceId.toString()); add("kind" to kind); add("page" to page.coerceAtLeast(1).toString())
            if (kind == "search") add("query" to query)
        }
        val (parsed, err) = with(Pair("[]", false)) { c ->
            c.get("feed", q).shape(Pair("[]", false)) {
                val o = JSONObject(it)
                Pair(o.optJSONArray("items")?.toString() ?: "[]", o.optBoolean("more", false))
            }
        }
        return Triple(parsed.first, parsed.second, err)
    }

    /** The torrent sources have no filters. */
    fun filters(): String = "[]"

    fun details(sourceId: Long, url: String): Pair<String, String> = with("{}") { c ->
        c.get("details", listOf("source" to sourceId.toString(), "url" to url)).shape("{}") { it }
    }

    fun chapters(sourceId: Long, url: String): Pair<String, String> = with("[]") { c ->
        c.get("episodes", listOf("source" to sourceId.toString(), "url" to url)).shape("[]") { it }
    }

    fun videos(sourceId: Long, episodeUrl: String): Pair<String, String> = with("[]") { c ->
        c.get("videos", listOf("source" to sourceId.toString(), "url" to episodeUrl)).shape("[]") { it }
    }

    /** The add-on's servers are never lazy, so there is nothing more to load. */
    fun loadHoster(token: String): Pair<String, String> = "[]" to ""

    /** Starts the torrent and gives the address to play. Mobile data first: off means no call at all. */
    fun resolve(token: String): Pair<String, String> = with("{}") { c ->
        if (metered() && c.mobileData() == false) return@with "{}" to OFF_ON_MOBILE
        val (json, err) = c.post("resolve", JSONObject().put("token", token).toString(), TorrentioClient.RESOLVE_MS).shape("{}") { it }
        // The address to play must be the add-on's own; any other is never opened.
        if (err.isEmpty() && !ownsUrl(try { JSONObject(json).optString("url") } catch (_: Exception) { "" })) {
            return@with "{}" to NOT_ITS_OWN
        }
        json to err
    }

    /**
     * The add-on's own answer about the version that loads (its `stats`, as text, whole: the app
     * reads the numbers, the state and the dry-spell time from it). Null when the add-on is not
     * running (this never starts it) or did not answer.
     */
    fun stats(hash: String): String? {
        val b = peek() ?: return null
        return TorrentioClient(b).stats(hash).getOrNull()
    }

    @Volatile private var wanted: String? = null
    @Volatile private var sentTo: String? = null

    /**
     * The settings the app keeps (the four names of the add-on's `settings`): sent now if the add-on
     * runs, and again by the first call after each start (a start has a new address). Never starts it.
     */
    fun settings(json: String) {
        wanted = json
        val b = peek() ?: return
        sendWanted(b)
    }

    /** Sends the kept settings, then the connection's word, so a change of the mobile-data setting is judged at once. */
    private fun sendWanted(base: String) {
        sentTo = base
        val json = wanted ?: return
        val c = TorrentioClient(base)
        c.setSettings(json)
        c.network(metered())
    }

    /** The player closed: a running add-on pauses what it was fetching (never starts it). */
    fun closeTorrent() {
        val b = peek() ?: return
        TorrentioClient(b).close()
    }
}
