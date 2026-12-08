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
    suspend fun mangaDetails(source: Source, url: String, memo: JsonObject? = null): SManga {
        val req = SManga.create().apply {
            this.url = url
            title = ""
            if (memo != null) this.memo = memo
        }
        val details = source.getMangaUpdate(req, emptyList(), fetchDetails = true, fetchChapters = false).manga
        if (details.urlOrEmpty().isEmpty()) details.url = url
        return details
    }

    suspend fun animeDetails(source: AnimeSource, url: String, memo: JsonObject? = null): SAnime {
        val req = SAnime.create().apply {
            this.url = url
            title = ""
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
