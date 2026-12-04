package dev.mangareader.app

import android.content.SharedPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Just enough of Android's settings store for the rule. */
private class MemPrefs : SharedPreferences {
    val map = HashMap<String, Any?>()
    override fun getAll(): MutableMap<String, *> = map
    override fun getString(k: String, d: String?) = map[k] as? String ?: d
    override fun getStringSet(k: String, d: MutableSet<String>?) = d
    override fun getInt(k: String, d: Int) = map[k] as? Int ?: d
    override fun getLong(k: String, d: Long) = map[k] as? Long ?: d
    override fun getFloat(k: String, d: Float) = map[k] as? Float ?: d
    override fun getBoolean(k: String, d: Boolean) = map[k] as? Boolean ?: d
    override fun contains(k: String) = map.containsKey(k)
    override fun registerOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) {}
    override fun unregisterOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) {}
    override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
        override fun putString(k: String, v: String?) = apply { map[k] = v }
        override fun putStringSet(k: String, v: MutableSet<String>?) = apply { map[k] = v }
        override fun putInt(k: String, v: Int) = apply { map[k] = v }
        override fun putLong(k: String, v: Long) = apply { map[k] = v }
        override fun putFloat(k: String, v: Float) = apply { map[k] = v }
        override fun putBoolean(k: String, v: Boolean) = apply { map[k] = v }
        override fun remove(k: String) = apply { map.remove(k) }
        override fun clear() = apply { map.clear() }
        override fun commit() = true
        override fun apply() {}
    }
}

class LanguageDefaultsTest {
    @Test
    fun aOneLanguageSiteShowsOnlyThatLanguage() {
        val p = MemPrefs()
        LanguageDefaults.apply(p, "en")
        assertTrue(p.getBoolean("ENFORCE_LANGUAGE_en", false))
    }

    @Test
    fun yourOwnChoiceIsKept() {
        val p = MemPrefs()
        p.edit().putBoolean("ENFORCE_LANGUAGE_ja", false).apply()
        LanguageDefaults.apply(p, "ja")
        assertFalse(p.getBoolean("ENFORCE_LANGUAGE_ja", true))
    }

    @Test
    fun mixedLanguageEntriesAreLeftAlone() {
        for (lang in listOf("all", "other", "none", "")) {
            val p = MemPrefs()
            LanguageDefaults.apply(p, lang)
            assertEquals(lang, 0, p.map.size)
        }
    }
}
