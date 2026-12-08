package dev.mangareader.app

import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.model.AnimeFilterList
import eu.kanade.tachiyomi.animesource.model.AnimeRelation
import eu.kanade.tachiyomi.animesource.model.AnimesPage
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.animesource.model.SAnimeEpisodeUpdate
import eu.kanade.tachiyomi.animesource.model.SAnimeSeasonUpdate
import eu.kanade.tachiyomi.animesource.model.SEpisode
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** Details asked of extensions that read the title they are given and answer without an address or title. */
class ExtensionCallsTest {
    private class FakeManga : Source {
        override val id = 1L
        override val name = "Fake"
        override val supportsLatest = false
        override suspend fun getPopularManga(page: Int) = MangasPage(emptyList(), false)
        override suspend fun getLatestUpdates(page: Int) = MangasPage(emptyList(), false)
        override suspend fun getSearchManga(page: Int, query: String, filters: FilterList) = MangasPage(emptyList(), false)
        override suspend fun getPageList(chapter: SChapter) = emptyList<Page>()
        override suspend fun getMangaUpdate(manga: SManga, chapters: List<SChapter>, fetchDetails: Boolean, fetchChapters: Boolean): SMangaUpdate {
            assertEquals("/title/1", manga.url)
            return SMangaUpdate(SManga.create().apply { description = "About it" }, emptyList())
        }
    }

    private class FakeAnime : AnimeSource {
        override val id = 2L
        override val name = "Fake"
        override val supportsLatest = false
        override suspend fun getPopularAnime(page: Int) = AnimesPage(emptyList(), false)
        override suspend fun getLatestUpdates(page: Int) = AnimesPage(emptyList(), false)
        override suspend fun getSearchAnime(page: Int, query: String, filters: AnimeFilterList) = AnimesPage(emptyList(), false)
        override suspend fun getAnimeEpisodeUpdate(anime: SAnime, episodes: List<SEpisode>, fetchDetails: Boolean, fetchEpisodes: Boolean) = SAnimeEpisodeUpdate(anime, episodes)
        override suspend fun getAnimeSeasonUpdate(anime: SAnime, seasons: List<SAnime>, fetchDetails: Boolean, fetchSeasons: Boolean) = SAnimeSeasonUpdate(anime, seasons)
        override suspend fun getRelatedAnimeList(anime: SAnime) = emptyList<AnimeRelation>()
        override suspend fun getAnimeDetails(anime: SAnime): SAnime {
            assertEquals("/anime/9", anime.url)
            return SAnime.create().apply { description = "About it" }
        }
    }

    @Test
    fun a_manga_answer_without_address_or_title_keeps_its_description_and_gets_the_address() {
        val d = runBlocking { ExtensionCalls.mangaDetails(FakeManga(), "/title/1") }
        assertEquals("About it", d.description)
        assertEquals("/title/1", d.url)
        assertEquals("", d.titleOrEmpty())
    }

    @Test
    fun an_anime_answer_without_address_or_title_keeps_its_description_and_gets_the_address() {
        val d = runBlocking { ExtensionCalls.animeDetails(FakeAnime(), "/anime/9") }
        assertEquals("About it", d.description)
        assertEquals("/anime/9", d.url)
        assertEquals("", d.titleOrEmpty())
    }

    @Test
    fun an_unset_address_reads_as_empty() {
        assertEquals("", SManga.create().urlOrEmpty())
        assertEquals("", SAnime.create().urlOrEmpty())
    }
}
