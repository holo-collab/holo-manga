@file:Suppress("PropertyName", "unused")

package eu.kanade.tachiyomi.source.model

import kotlinx.serialization.json.JsonObject
import java.io.Serializable

interface SManga : Serializable {

    var url: String

    var title: String

    var altTitles: List<String>
        get() = emptyList()
        set(_) {}

    var thumbnail_url: String?

    var banner: String?
        get() = null
        set(_) {}

    var artist: String?

    var author: String?

    var status: Int

    var language: String?
        get() = null
        set(_) {}

    var originalLanguage: String?
        get() = null
        set(_) {}

    var contentRating: ContentRating?
        get() = null
        set(_) {}

    var rating: Rating?
        get() = null
        set(_) {}

    var description: String?

    var genre: String?

    var externalLinks: List<ExternalLink>
        get() = emptyList()
        set(_) {}

    var extraInfo: List<ExtraInfo>
        get() = emptyList()
        set(_) {}

    var trackers: Map<Tracker, String>
        get() = emptyMap()
        set(_) {}

    var stats: Stats
        get() = Stats()
        set(_) {}

    var readingMode: ReadingMode?
        get() = null
        set(_) {}

    var update_strategy: UpdateStrategy

    var initialized: Boolean

    /**
     * Extra metadata associated with the manga.
     *
     * @since tachiyomix 1.6
     */
    var memo: JsonObject

    fun getGenres(): List<String>? {
        if (genre.isNullOrBlank()) return null
        return genre?.split(", ")?.map { it.trim() }?.filterNot { it.isBlank() }?.distinct()
    }

    fun setGenres(genres: List<String>?) {
        genre = genres?.map { it.trim() }?.filterNot { it.isBlank() }?.distinct()?.joinToString(", ")?.ifBlank { null }
    }

    fun copy() = create().also {
        it.url = url
        it.title = title
        it.altTitles = altTitles
        it.artist = artist
        it.author = author
        it.description = description
        it.genre = genre
        it.status = status
        it.thumbnail_url = thumbnail_url
        it.banner = banner
        it.language = language
        it.originalLanguage = originalLanguage
        it.contentRating = contentRating
        it.rating = rating
        it.externalLinks = externalLinks
        it.extraInfo = extraInfo
        it.trackers = trackers
        it.stats = stats
        it.readingMode = readingMode
        it.update_strategy = update_strategy
        it.initialized = initialized
        it.memo = memo
    }

    class Rating(
        val score: Int,
        val votes: Int? = null,
    ) : Serializable

    class ExternalLink(
        val label: String,
        val url: String,
        val language: String? = null,
    ) : Serializable

    class ExtraInfo(
        val label: String,
        val value: String,
    ) : Serializable

    enum class Tracker {
        AniList,
        Bangumi,
        Comick,
        Hikka,
        Kitsu,
        MangaBaka,
        MangaUpdates,
        MyAnimeList,
        Shikimori,
        AnimePlanet,
        NovelUpdates,
    }

    data class Stats(
        val views: Long? = null,
        val likes: Long? = null,
        val followers: Long? = null,
    ) : Serializable

    enum class ContentRating {
        Everyone,
        Teen,
        Mature,
        Adults,
    }

    enum class ReadingMode {
        RightToLeft,
        LeftToRight,
        LongStrip,
    }

    companion object {
        const val UNKNOWN = 0
        const val ONGOING = 1
        const val COMPLETED = 2
        const val LICENSED = 3
        const val PUBLISHING_FINISHED = 4
        const val CANCELLED = 5
        const val ON_HIATUS = 6
        const val DROPPED = 7
        const val UPCOMING = 8

        fun create(): SManga {
            return SMangaImpl()
        }
    }
}
