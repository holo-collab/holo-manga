package holo

import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.model.AnimeRelation
import eu.kanade.tachiyomi.animesource.model.AnimesPage
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.animesource.model.SAnimeEpisodeUpdate
import eu.kanade.tachiyomi.animesource.model.SAnimeSeasonUpdate
import eu.kanade.tachiyomi.animesource.model.SEpisode
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.model.MangasPage
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import kotlinx.serialization.json.JsonObject
import mihon.core.common.extensions.EMPTY
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * A title's details, asked of extensions that do what many real ones do: read the title they
 * are given (its address must be set, as Mihon sets it) and answer with an object that carries
 * the description and the rest but not the address or the title (Mihon never reads those from
 * the answer; reading an unset one throws "lateinit property url has not been initialized").
 */
class DetailsCallTest {
    private class FakeManga(val onTitle: (String) -> Unit = {}) : Source {
        override val id = 1L
        override val name = "Fake"
        override val supportsLatest = false
        override suspend fun getPopularManga(page: Int) = MangasPage(emptyList(), false)
        override suspend fun getLatestUpdates(page: Int) = MangasPage(emptyList(), false)
        override suspend fun getSearchManga(page: Int, query: String, filters: eu.kanade.tachiyomi.source.model.FilterList) = MangasPage(emptyList(), false)
        override suspend fun getPageList(chapter: SChapter) = emptyList<Page>()
        override suspend fun getMangaUpdate(manga: SManga, chapters: List<SChapter>, fetchDetails: Boolean, fetchChapters: Boolean): SMangaUpdate {
            // Throws like Kotlin does when the address was never set.
            assertEquals("/title/1", manga.url)
            onTitle(manga.title)
            val answer = SManga.create().apply { description = "About it"; author = "Someone"; genre = "A, B"; status = 1 }
            return SMangaUpdate(answer, emptyList())
        }
    }

    private var lastMangaTitle = ""
    private var lastAnimeTitle = ""

    private class FakeAnime(val onTitle: (String) -> Unit = {}) : AnimeSource {
        override val id = 2L
        override val name = "Fake"
        override val supportsLatest = false
        override suspend fun getPopularAnime(page: Int) = AnimesPage(emptyList(), false)
        override suspend fun getLatestUpdates(page: Int) = AnimesPage(emptyList(), false)
        override suspend fun getSearchAnime(page: Int, query: String, filters: eu.kanade.tachiyomi.animesource.model.AnimeFilterList) = AnimesPage(emptyList(), false)
        override suspend fun getAnimeEpisodeUpdate(anime: SAnime, episodes: List<SEpisode>, fetchDetails: Boolean, fetchEpisodes: Boolean) = SAnimeEpisodeUpdate(anime, episodes)
        override suspend fun getAnimeSeasonUpdate(anime: SAnime, seasons: List<SAnime>, fetchDetails: Boolean, fetchSeasons: Boolean) = SAnimeSeasonUpdate(anime, seasons)
        override suspend fun getRelatedAnimeList(anime: SAnime) = emptyList<AnimeRelation>()
        override suspend fun getAnimeDetails(anime: SAnime): SAnime {
            assertEquals("/anime/9", anime.url)
            onTitle(anime.title)
            return SAnime.create().apply { description = "About it"; author = "Studio"; genre = "A, B"; status = 2 }
        }
        override suspend fun getEpisodeList(anime: SAnime): List<SEpisode> {
            assertEquals("/anime/9", anime.url)
            onTitle(anime.title)
            return listOf(SEpisode.create().apply { url = "/ep/1"; name = "Ep 1"; episode_number = 1f })
        }
    }

    @Test
    fun a_manga_whose_extension_answers_without_an_address_or_title_still_gets_its_details() {
        val out = detailsOf(Loaded(FakeManga(), null, "pkg", false), "/title/1", JsonObject.EMPTY)
        assertEquals("About it", out.getString("description"))
        assertEquals("Someone", out.getString("author"))
        assertEquals("/title/1", out.getString("url"))
        assertEquals("", out.getString("title"))
    }

    @Test
    fun an_anime_whose_extension_answers_without_an_address_or_title_still_gets_its_details() {
        val out = detailsOf(Loaded(null, FakeAnime(), "pkg", false), "/anime/9", JsonObject.EMPTY)
        assertEquals("About it", out.getString("description"))
        assertEquals("Studio", out.getString("author"))
        assertEquals("/anime/9", out.getString("url"))
    }

    @Test
    fun details_and_chapters_forward_title_when_provided() {
        detailsOf(Loaded(FakeManga { lastMangaTitle = it }, null, "pkg", false), "/title/1", JsonObject.EMPTY, "My Manga")
        assertEquals("My Manga", lastMangaTitle)
        chaptersOf(Loaded(FakeManga { lastMangaTitle = it }, null, "pkg", false), "/title/1", JsonObject.EMPTY, "My Manga Again")
        assertEquals("My Manga Again", lastMangaTitle)

        lastAnimeTitle = ""
        detailsOf(Loaded(null, FakeAnime { lastAnimeTitle = it }, "pkg", false), "/anime/9", JsonObject.EMPTY, "Aristocrat S3")
        assertEquals("Aristocrat S3", lastAnimeTitle)
        val eps = chaptersOf(Loaded(null, FakeAnime { lastAnimeTitle = it }, "pkg", false), "/anime/9", JsonObject.EMPTY, "Aristocrat S3 Ep")
        assertEquals("Aristocrat S3 Ep", lastAnimeTitle)
        assertEquals(1, eps.length())
    }
}
