package holo

import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

class LanguageDefaultsTest {
    init {
        System.setProperty("holo.data", Files.createTempDirectory("holo-lang").toString())
    }

    private fun fresh(name: String) = Prefs.open("lang_test_${name}_${System.nanoTime()}")

    @Test
    fun a_one_language_site_shows_only_that_language() {
        val p = fresh("en")
        LanguageDefaults.apply(p, "en")
        assertTrue(p.getBoolean("ENFORCE_LANGUAGE_en", false))
    }

    @Test
    fun your_own_choice_is_kept() {
        val p = fresh("ja")
        p.edit().putBoolean("ENFORCE_LANGUAGE_ja", false).apply()
        LanguageDefaults.apply(p, "ja")
        assertFalse(p.getBoolean("ENFORCE_LANGUAGE_ja", true))
    }

    @Test
    fun mixed_language_entries_are_left_alone() {
        for (lang in listOf("all", "other", "none", "")) {
            val p = fresh(lang.ifEmpty { "blank" })
            LanguageDefaults.apply(p, lang)
            assertEquals(0, p.all.size, lang)
        }
    }
}
