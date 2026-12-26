package dev.mangareader.app

import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import kotlinx.serialization.json.JsonObject
import java.util.concurrent.ConcurrentHashMap

/**
 * How both hosts (the phone's and the desktop helper's) ask an extension for a title's details.
 * One copy, so a fix to what an extension may leave unset reaches both.
 */
object ExtensionCalls {
    const val FOREGROUND_UPDATE_TIMEOUT_MS = 45_000L
    const val BACKGROUND_UPDATE_TIMEOUT_MS = 60_000L
    private const val PAIRED_UPDATE_TTL_MS = 15_000L

    /** Priority-ordered runnable for `pageExecutor` (lower priority number runs first; FIFO within ties). */
    class PrioritizedTask(
        val priority: Int,
        val seq: Long,
        val epoch: Long,
        private val action: Runnable,
    ) : Runnable, Comparable<PrioritizedTask> {
        override fun run() = action.run()
        override fun compareTo(other: PrioritizedTask): Int {
            val c = priority.compareTo(other.priority)
            return if (c != 0) c else seq.compareTo(other.seq)
        }
    }

    fun pageExecutor(workers: Int = 4, capacity: Int = 64) = java.util.concurrent.ThreadPoolExecutor(
        workers, workers, 0L, java.util.concurrent.TimeUnit.MILLISECONDS,
        java.util.concurrent.PriorityBlockingQueue<Runnable>(capacity),
    )

    fun <T> pageOperation(limitMs: Long = 90_000L, block: suspend () -> T): T =
        kotlinx.coroutines.runBlocking(kotlinx.coroutines.Dispatchers.IO) {
            kotlinx.coroutines.withTimeout(limitMs) { block() }
        }

    fun <T> pagePermit(
        permit: java.util.concurrent.Semaphore,
        limitMs: Long = 10_000L,
        block: () -> T,
    ): T {
        if (!permit.tryAcquire(limitMs, java.util.concurrent.TimeUnit.MILLISECONDS)) {
            throw java.util.concurrent.TimeoutException("The page queue took too long")
        }
        try { return block() } finally { permit.release() }
    }

    suspend fun mangaUpdate(
        source: Source,
        url: String,
        memo: JsonObject? = null,
        title: String = "",
        fetchDetails: Boolean = true,
        fetchChapters: Boolean = true,
        limitMs: Long = FOREGROUND_UPDATE_TIMEOUT_MS,
    ): SMangaUpdate {
        val (plain, carried) = MemoUrl.decode(url)
        val req = SManga.create().apply {
            this.url = plain
            this.title = title
            this.memo = memo ?: carried
        }
        val upd = kotlinx.coroutines.withTimeout(limitMs) {
            source.getMangaUpdate(req, emptyList(), fetchDetails = fetchDetails, fetchChapters = fetchChapters)
        }
        if (upd.manga.urlOrEmpty().isEmpty()) upd.manga.url = plain
        // Details answered without the title's memo keep the one it came with, so the stored address keeps it too.
        if (upd.manga.memo.isEmpty()) upd.manga.memo = req.memo
        return upd
    }

    /**
     * A title's page on its site, as the extension builds it (Mihon's getMangaUrl / getAnimeUrl):
     * some keep only an id, such as MangaDot's "175" for /manga/175. [fallback] when the
     * extension cannot say.
     */
    fun titleWebUrl(source: Any?, url: String, title: String, fallback: String): String {
        val page = try {
            when (source) {
                is eu.kanade.tachiyomi.source.online.HttpSource ->
                    source.getMangaUrl(SManga.create().apply { MemoUrl.decode(url).let { (u, m) -> this.url = u; this.memo = m }; this.title = title })
                is eu.kanade.tachiyomi.animesource.online.AnimeHttpSource ->
                    source.getAnimeUrl(SAnime.create().apply { MemoUrl.decode(url).let { (u, m) -> this.url = u; this.memo = m }; this.title = title })
                else -> null
            }
        } catch (_: Throwable) {
            null
        }
        return page?.takeIf { it.startsWith("http") } ?: fallback
    }

    suspend fun mangaDetails(source: Source, url: String, memo: JsonObject? = null, title: String = ""): SManga {
        return mangaUpdate(source, url, memo = memo, title = title, fetchDetails = true, fetchChapters = false).manga
    }

    /**
     * Shares one foreground `getMangaUpdate(fetchDetails = true, fetchChapters = true)` call
     * between paired details and chapters fetches so single-page extensions (e.g. HentaiFox)
     * are queried once instead of twice sequentially on open/refresh.
     */
    class ForegroundUpdateCache(
        private val now: () -> Long = System::currentTimeMillis,
        private val ttlMs: Long = PAIRED_UPDATE_TTL_MS,
    ) {
        private data class Cached(val atMs: Long, val update: SMangaUpdate?, val error: Throwable?)

        private val cached = ConcurrentHashMap<String, Cached>()
        private val pendingDetails = ConcurrentHashMap<String, Long>()

        fun markDetailsRequested(sourceId: Long, url: String) {
            val t = now()
            if (pendingDetails.size > 32) {
                pendingDetails.entries.removeIf { t - it.value > ttlMs }
            }
            pendingDetails["$sourceId:$url"] = t
        }

        private fun takePairedDetails(key: String, t: Long): Boolean {
            val marked = pendingDetails.remove(key) ?: return false
            return t - marked <= ttlMs
        }

        fun getOrFetch(
            sourceId: Long,
            url: String,
            forDetails: Boolean,
            fetch: (both: Boolean) -> SMangaUpdate,
        ): SMangaUpdate {
            val key = "$sourceId:$url"
            val t = now()
            if (cached.size > 32) {
                cached.entries.removeIf { t - it.value.atMs > ttlMs }
            }
            val existing = cached.remove(key)
            if (existing != null && t - existing.atMs <= ttlMs) {
                if (existing.error != null) throw existing.error
                if (existing.update != null) return existing.update
            }
            val both = forDetails || takePairedDetails(key, t)
            if (forDetails) pendingDetails.remove(key)
            return try {
                val upd = fetch(both)
                if (both) {
                    cached[key] = Cached(now(), upd, null)
                }
                upd
            } catch (err: Throwable) {
                if (both) {
                    cached[key] = Cached(now(), null, err)
                }
                throw err
            }
        }
    }

    suspend fun animeDetails(source: AnimeSource, url: String, memo: JsonObject? = null, title: String = ""): SAnime {
        val (plain, carried) = MemoUrl.decode(url)
        val req = SAnime.create().apply {
            this.url = plain
            this.title = title
            this.memo = memo ?: carried
        }
        val details = source.getAnimeDetails(req)
        if (details.urlOrEmpty().isEmpty()) details.url = plain
        if (details.memo.isEmpty()) details.memo = req.memo
        return details
    }
}

/*
 * An extension's answer may leave the address or the title unset: those are Kotlin "lateinit"
 * fields, and reading one that was never set throws. Mihon never reads the address from an
 * answer and reads the title inside a try (an unset one counts as empty), so an answer
 * without them is normal. These readers do the same.
 */
private inline fun unsetAsEmpty(read: () -> String): String = try { read() } catch (_: UninitializedPropertyAccessException) { "" }

fun SManga.urlOrEmpty(): String = unsetAsEmpty { url }
fun SManga.titleOrEmpty(): String = unsetAsEmpty { title }
fun SAnime.urlOrEmpty(): String = unsetAsEmpty { url }
fun SAnime.titleOrEmpty(): String = unsetAsEmpty { title }
