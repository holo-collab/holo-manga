package dev.mangareader.app

import android.content.Context

/**
 * Play Store stub: Torrentio routing is disabled in the Google Play build.
 */
class TorrentioRoute {
    companion object {
        private val INSTANCE = TorrentioRoute()
        fun of(context: Context): TorrentioRoute = INSTANCE
        fun ownsSource(sourceId: Long): Boolean = false
        fun videosWaitS(sourceId: Long, normal: Long): Long = normal
        fun resolveWaitS(token: String, normal: Long): Long = normal
    }

    fun owns(sourceId: Long): Boolean = false
    fun ownsToken(token: String): Boolean = false
    fun ownsUrl(url: String): Boolean = false
    fun stats(hash: String): String? = null
    fun settings(json: String) {}
    fun closeTorrent() {}
}
