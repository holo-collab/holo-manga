package holo

import android.content.SharedPreferences

/**
 * Sites that come in one entry per language but only filter by that language when their
 * own "Enforce Language" setting is ticked (E-Hentai). Left off, every language entry shows
 * every language. It is ticked once, the first time; a choice made since is kept.
 * The phone app does the same (dev.mangareader.app.LanguageDefaults).
 */
object LanguageDefaults {
    private val MIXED = setOf("all", "other", "none", "")

    fun apply(prefs: SharedPreferences, lang: String) {
        if (lang in MIXED) return
        val key = "ENFORCE_LANGUAGE_$lang"
        if (!prefs.contains(key)) prefs.edit().putBoolean(key, true).apply()
    }
}
