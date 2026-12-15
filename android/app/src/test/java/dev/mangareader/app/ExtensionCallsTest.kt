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
import tachiyomi.core.common.util.lang.awaitSingle
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** Details asked of extensions that read the title they are given and answer without an address or title. */
class ExtensionCallsTest {
    @Test
    fun a_page_resolver_that_never_answers_is_cancelled() {
        var cancelled = false
        try {
            ExtensionCalls.pageOperation(1L) {
                try { kotlinx.coroutines.awaitCancellation() } finally { cancelled = true }
            }
            org.junit.Assert.fail("a resolver must finish")
        } catch (_: kotlinx.coroutines.TimeoutCancellationException) {
            org.junit.Assert.assertTrue(cancelled)
        }
    }

    @Test
    fun cancellation_releases_the_page_permit() {
        val permit = java.util.concurrent.Semaphore(1)
        try {
            ExtensionCalls.pagePermit(permit, 1L) {
                ExtensionCalls.pageOperation(1L) { kotlinx.coroutines.awaitCancellation() }
            }
        } catch (_: kotlinx.coroutines.TimeoutCancellationException) { }
        assertEquals(1, permit.availablePermits())
    }

    @Test
    fun an_unavailable_page_permit_times_out_without_releasing_another_call() {
        val permit = java.util.concurrent.Semaphore(0)
        try {
            ExtensionCalls.pagePermit(permit, 1L) { org.junit.Assert.fail("no permit") }
            org.junit.Assert.fail("must time out")
        } catch (_: java.util.concurrent.TimeoutException) { }
        assertEquals(0, permit.availablePermits())
    }

    @Test
    fun cancellation_reaches_a_synchronous_rx_subscription_before_subscribe_returns() {
        val subscribed = java.util.concurrent.CountDownLatch(1)
        val cancelled = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val executor = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            val task = executor.submit {
                try {
                    ExtensionCalls.pageOperation(500L) {
                        rx.Observable.create<String> { subscriber ->
                            subscriber.add(rx.subscriptions.Subscriptions.create { cancelled.countDown() })
                            subscribed.countDown()
                            release.await(5, java.util.concurrent.TimeUnit.SECONDS)
                        }.awaitSingle()
                    }
                } catch (_: kotlinx.coroutines.TimeoutCancellationException) { }
            }
            org.junit.Assert.assertTrue(subscribed.await(5, java.util.concurrent.TimeUnit.SECONDS))
            org.junit.Assert.assertTrue(cancelled.await(5, java.util.concurrent.TimeUnit.SECONDS))
            release.countDown()
            task.get(5, java.util.concurrent.TimeUnit.SECONDS)
        } finally {
            release.countDown()
            executor.shutdownNow()
        }
    }

    @Test
    fun a_new_page_passes_old_queued_pages_and_a_full_queue_rejects_explicitly() {
        val pool = ExtensionCalls.pageExecutor(workers = 1, capacity = 2)
        val started = java.util.concurrent.CountDownLatch(1)
        val release = java.util.concurrent.CountDownLatch(1)
        val finished = java.util.concurrent.CountDownLatch(2)
        val order = java.util.Collections.synchronizedList(mutableListOf<String>())
        try {
            pool.execute { started.countDown(); release.await(5, java.util.concurrent.TimeUnit.SECONDS) }
            org.junit.Assert.assertTrue(started.await(5, java.util.concurrent.TimeUnit.SECONDS))
            pool.execute { order.add("old"); finished.countDown() }
            pool.execute { order.add("new"); finished.countDown() }
            try {
                pool.execute { org.junit.Assert.fail("full queue accepted work") }
                org.junit.Assert.fail("must reject explicitly")
            } catch (_: java.util.concurrent.RejectedExecutionException) { }
            release.countDown()
            org.junit.Assert.assertTrue(finished.await(5, java.util.concurrent.TimeUnit.SECONDS))
            assertEquals(listOf("new", "old"), order)
        } finally {
            release.countDown()
            pool.shutdownNow()
        }
    }

    @Test
    fun aTitlesPageComesFromTheExtensionAndFallsBackWhenItCannotSay() {
        val dot = object : eu.kanade.tachiyomi.source.online.HttpSource() {
            override val name = "MangaDot"
            override val lang = "en"
            override val supportsLatest = false
            override val baseUrl = "https://mangadot.to"
            override fun getMangaUrl(manga: SManga) = "$baseUrl/manga/${manga.url}"
        }
        assertEquals("https://mangadot.to/manga/175", ExtensionCalls.titleWebUrl(dot, "175", "Omniscient Reader's Viewpoint", "https://mangadot.to/175"))
        val broken = object : eu.kanade.tachiyomi.source.online.HttpSource() {
            override val name = "Broken"
            override val lang = "en"
            override val supportsLatest = false
            override val baseUrl = "https://b.example"
            override fun getMangaUrl(manga: SManga): String = throw IllegalStateException("no")
        }
        assertEquals("https://b.example/7", ExtensionCalls.titleWebUrl(broken, "7", "", "https://b.example/7"))
        assertEquals("https://x.example/1", ExtensionCalls.titleWebUrl(null, "1", "", "https://x.example/1"))
    }

    private class FakeManga(val onTitle: (String) -> Unit = {}) : Source {
        override val id = 1L
        override val name = "Fake"
        override val supportsLatest = false
        override suspend fun getPopularManga(page: Int) = MangasPage(emptyList(), false)
        override suspend fun getLatestUpdates(page: Int) = MangasPage(emptyList(), false)
        override suspend fun getSearchManga(page: Int, query: String, filters: FilterList) = MangasPage(emptyList(), false)
        override suspend fun getPageList(chapter: SChapter) = emptyList<Page>()
        override suspend fun getMangaUpdate(manga: SManga, chapters: List<SChapter>, fetchDetails: Boolean, fetchChapters: Boolean): SMangaUpdate {
            assertEquals("/title/1", manga.url)
            onTitle(manga.title)
            return SMangaUpdate(SManga.create().apply { description = "About it" }, emptyList())
        }
    }

    private var seenMangaTitle = ""
    private var seenAnimeTitle = ""

    private class FakeAnime(val onTitle: (String) -> Unit = {}) : AnimeSource {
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
            onTitle(anime.title)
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

    @Test
    fun details_calls_forward_non_empty_titles() {
        runBlocking { ExtensionCalls.mangaDetails(FakeManga { seenMangaTitle = it }, "/title/1", title = "My Manga") }
        assertEquals("My Manga", seenMangaTitle)
        runBlocking { ExtensionCalls.animeDetails(FakeAnime { seenAnimeTitle = it }, "/anime/9", title = "Aristocrat S3") }
        assertEquals("Aristocrat S3", seenAnimeTitle)
    }

    @Test
    fun foreground_update_cache_coalesces_paired_details_and_chapters_to_one_fetch() {
        var calls = 0
        val cache = ExtensionCalls.ForegroundUpdateCache()
        val ch = SChapter.create().apply { url = "/c/1"; name = "Chapter 1" }
        val source = object : Source {
            override val id = 7L
            override val name = "HentaiFox"
            override val supportsLatest = false
            override suspend fun getPopularManga(page: Int) = MangasPage(emptyList(), false)
            override suspend fun getLatestUpdates(page: Int) = MangasPage(emptyList(), false)
            override suspend fun getSearchManga(page: Int, query: String, filters: FilterList) = MangasPage(emptyList(), false)
            override suspend fun getPageList(chapter: SChapter) = emptyList<Page>()
            override suspend fun getMangaUpdate(manga: SManga, chapters: List<SChapter>, fetchDetails: Boolean, fetchChapters: Boolean): SMangaUpdate {
                calls++
                org.junit.Assert.assertTrue(fetchDetails && fetchChapters)
                return SMangaUpdate(SManga.create().apply { url = manga.url; description = "Gallery" }, listOf(ch))
            }
        }
        cache.markDetailsRequested(7L, "/gallery/1/")
        val detailsUpd = cache.getOrFetch(7L, "/gallery/1/", forDetails = true) { both ->
            runBlocking { ExtensionCalls.mangaUpdate(source, "/gallery/1/", fetchDetails = true, fetchChapters = both) }
        }
        val chaptersUpd = cache.getOrFetch(7L, "/gallery/1/", forDetails = false) { both ->
            runBlocking { ExtensionCalls.mangaUpdate(source, "/gallery/1/", fetchDetails = both, fetchChapters = true) }
        }
        assertEquals(1, calls)
        assertEquals("Gallery", detailsUpd.manga.description)
        assertEquals(1, chaptersUpd.chapters.size)
    }

    @Test
    fun paired_chapters_running_before_details_also_coalesces_to_one_fetch() {
        var calls = 0
        val cache = ExtensionCalls.ForegroundUpdateCache()
        val ch = SChapter.create().apply { url = "/c/1"; name = "Chapter 1" }
        val source = object : Source {
            override val id = 7L
            override val name = "HentaiFox"
            override val supportsLatest = false
            override suspend fun getPopularManga(page: Int) = MangasPage(emptyList(), false)
            override suspend fun getLatestUpdates(page: Int) = MangasPage(emptyList(), false)
            override suspend fun getSearchManga(page: Int, query: String, filters: FilterList) = MangasPage(emptyList(), false)
            override suspend fun getPageList(chapter: SChapter) = emptyList<Page>()
            override suspend fun getMangaUpdate(manga: SManga, chapters: List<SChapter>, fetchDetails: Boolean, fetchChapters: Boolean): SMangaUpdate {
                calls++
                org.junit.Assert.assertTrue(fetchDetails && fetchChapters)
                return SMangaUpdate(SManga.create().apply { url = manga.url; description = "Gallery" }, listOf(ch))
            }
        }
        cache.markDetailsRequested(7L, "/gallery/2/")
        val chaptersUpd = cache.getOrFetch(7L, "/gallery/2/", forDetails = false) { both ->
            runBlocking { ExtensionCalls.mangaUpdate(source, "/gallery/2/", fetchDetails = both, fetchChapters = true) }
        }
        val detailsUpd = cache.getOrFetch(7L, "/gallery/2/", forDetails = true) { both ->
            runBlocking { ExtensionCalls.mangaUpdate(source, "/gallery/2/", fetchDetails = true, fetchChapters = both) }
        }
        assertEquals(1, calls)
        assertEquals("Gallery", detailsUpd.manga.description)
        assertEquals(1, chaptersUpd.chapters.size)
    }

    @Test
    fun hanging_manga_update_times_out_instead_of_blocking_indefinitely() {
        val hanging = object : Source {
            override val id = 7L
            override val name = "HentaiFox"
            override val supportsLatest = false
            override suspend fun getPopularManga(page: Int) = MangasPage(emptyList(), false)
            override suspend fun getLatestUpdates(page: Int) = MangasPage(emptyList(), false)
            override suspend fun getSearchManga(page: Int, query: String, filters: FilterList) = MangasPage(emptyList(), false)
            override suspend fun getPageList(chapter: SChapter) = emptyList<Page>()
            override suspend fun getMangaUpdate(manga: SManga, chapters: List<SChapter>, fetchDetails: Boolean, fetchChapters: Boolean): SMangaUpdate {
                kotlinx.coroutines.awaitCancellation()
            }
        }
        try {
            runBlocking { ExtensionCalls.mangaUpdate(hanging, "/gallery/1/", limitMs = 20L) }
            org.junit.Assert.fail("hanging mangaUpdate must time out")
        } catch (_: kotlinx.coroutines.TimeoutCancellationException) { }
    }
}
