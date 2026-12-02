package holo

import android.text.FontFallback
import java.awt.Font
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class FontFallbackTest {
    private class FakeFont(name: String, private val has: Set<Int>) : Font(name, PLAIN, 1) {
        override fun canDisplay(codePoint: Int) = codePoint in has
    }

    @Test
    fun the_first_font_that_has_the_character_is_picked() {
        val latin = FakeFont("Latin", setOf('a'.code))
        val japanese = FakeFont("Japanese", setOf('日'.code))
        assertEquals("Japanese", FontFallback.pick('日'.code, listOf(latin, japanese))?.name)
        assertNull(FontFallback.pick('한'.code, listOf(latin, japanese)))
    }

    @Test
    fun well_known_fonts_for_asian_text_are_tried_first() {
        val order = FontFallback.order(listOf("Arial", "Some Font", "Noto Sans CJK JP", "Yu Gothic", "Malgun Gothic"))
        assertEquals(listOf("Noto Sans CJK JP", "Yu Gothic", "Malgun Gothic", "Arial", "Some Font"), order)
    }
}
