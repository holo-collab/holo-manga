package dev.mangareader.app

import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.model.SManga
import kotlinx.serialization.json.JsonObject

/**
 * How both hosts (the phone's and the desktop helper's) ask an extension for a title's details.
 * One copy, so a fix to what an extension may leave unset reaches both.
 */
object ExtensionCalls {
    fun pageExecutor(workers: Int = 4, capacity: Int = 32) = java.util.concurrent.ThreadPoolExecutor(
        workers, workers, 0L, java.util.concurrent.TimeUnit.MILLISECONDS,
        object : java.util.concurrent.LinkedBlockingDeque<Runnable>(capacity) {
            override fun offer(task: Runnable): Boolean = offerFirst(task)
        },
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

    suspend fun mangaDetails(source: Source, url: String, memo: JsonObject? = null, title: String = ""): SManga {
        val req = SManga.create().apply {
            this.url = url
            this.title = title
            if (memo != null) this.memo = memo
        }
        val details = source.getMangaUpdate(req, emptyList(), fetchDetails = true, fetchChapters = false).manga
        if (details.urlOrEmpty().isEmpty()) details.url = url
        return details
    }

    suspend fun animeDetails(source: AnimeSource, url: String, memo: JsonObject? = null, title: String = ""): SAnime {
        val req = SAnime.create().apply {
            this.url = url
            this.title = title
            if (memo != null) this.memo = memo
        }
        val details = source.getAnimeDetails(req)
        if (details.urlOrEmpty().isEmpty()) details.url = url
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
