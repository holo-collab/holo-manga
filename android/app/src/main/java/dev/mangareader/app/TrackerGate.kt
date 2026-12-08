package dev.mangareader.app

import android.content.Context
import eu.kanade.tachiyomi.source.online.HttpSource

/**
 * The way a self-hosted server's tracker updates leave the phone: through the extension's own
 * connection, and reading its saved settings. Rust calls these only while a self-hosted switch
 * is on. The window sets [ext] to its host; the closed-app job sets the one it made.
 */
object TrackerGate {
    @Volatile @JvmField var ext: ExtensionHost? = null

    @JvmStatic fun request(sourceId: Long, method: String, url: String, headersJson: String, body: String?): String {
        val host = ext
        host?.ensureLoaded()
        val client = (host?.sourceObject(sourceId) as? HttpSource)?.client
        return TrackerGateCore.answer(client, method, url, headersJson, body)
    }

    @JvmStatic fun setting(sourceId: Long, key: String): String? {
        val host = ext ?: return null
        host.ensureLoaded()
        val prefs = host.preferencesOf(sourceId, TrackerGateCore.prefsName(sourceId)) ?: return null
        return TrackerGateCore.setting({ prefs.getString(it, null) }, key)
    }
}
