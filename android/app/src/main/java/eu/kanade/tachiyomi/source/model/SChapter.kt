@file:Suppress("PropertyName", "unused")
@file:OptIn(kotlin.time.ExperimentalTime::class)

package eu.kanade.tachiyomi.source.model

import kotlinx.serialization.json.JsonObject
import java.io.Serializable
import kotlin.time.Instant

interface SChapter : Serializable {

    var url: String

    var name: String

    var thumbnail: Thumbnail?
        get() = null
        set(_) {}

    var volume: String?
        get() = null
        set(_) {}

    var chapter_number: Float

    var number: String?
        get() = null
        set(_) {}

    var scanlator: String?

    var date_upload: Long

    var language: String?
        get() = null
        set(_) {}

    var contentAccess: ContentAccess
        get() = ContentAccess.Open
        set(_) {}

    var note: String?
        get() = null
        set(_) {}

    var stats: Stats
        get() = Stats()
        set(_) {}

    var hasMusic: Boolean
        get() = false
        set(_) {}

    /**
     * Extra metadata associated with the chapter.
     *
     * @since tachiyomix 1.6
     */
    var memo: JsonObject

    fun getScanlators(): List<String>? {
        if (scanlator.isNullOrBlank()) return null
        return scanlator?.split(", ")?.map { it.trim() }?.filterNot { it.isBlank() }?.distinct()
    }

    fun setScanlators(scanlators: List<String>?) {
        scanlator = scanlators?.map { it.trim() }?.filterNot { it.isBlank() }?.distinct()?.joinToString(", ")?.ifBlank { null }
    }

    fun copyFrom(other: SChapter) {
        name = other.name
        url = other.url
        date_upload = other.date_upload
        volume = other.volume
        chapter_number = other.chapter_number
        number = other.number
        scanlator = other.scanlator
        language = other.language
        contentAccess = other.contentAccess
        note = other.note
        stats = other.stats
        thumbnail = other.thumbnail
        hasMusic = other.hasMusic
        memo = other.memo
    }

    data class Thumbnail(
        val url: String,
        val aspectRatio: Double = 1.0,
    ) : Serializable

    data class Stats(
        val views: Long? = null,
        val likes: Long? = null,
    ) : Serializable

    sealed interface ContentAccess : Serializable {
        data object Open : ContentAccess
        data object Unlocked : ContentAccess
        data object Locked : ContentAccess
        data class Scheduled(val unlockAt: Instant) : ContentAccess
    }

    companion object {
        fun create(): SChapter {
            return SChapterImpl()
        }
    }
}
