package holo

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Typeface
import android.text.Html
import android.text.Layout
import android.text.SpannableString
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import android.text.style.MetricAffectingSpan
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue

/** Text drawn into pictures, as extensions that show a page of text (xkcd's hover text, novels) do it. */
class TextDrawingTest {
    private fun paint(size: Float = 30f) = TextPaint().apply { color = 0xff000000.toInt(); textSize = size; typeface = Typeface.DEFAULT; isAntiAlias = true }

    @Test
    fun long_text_wraps_inside_the_width_and_grows_downwards() {
        val one = StaticLayout("Short", paint(), 900, Layout.Alignment.ALIGN_NORMAL, 1.1f, 2f, true)
        val many = StaticLayout("word ".repeat(200), paint(), 900, Layout.Alignment.ALIGN_NORMAL, 1.1f, 2f, true)
        assertEquals(1, one.lineCount)
        assertTrue(many.lineCount > 5, "lines: ${many.lineCount}")
        assertTrue(many.height > one.height * 5)
    }

    @Test
    fun explicit_line_breaks_start_new_lines() {
        assertEquals(4, StaticLayout("a\nb\n\nc", paint(), 900, Layout.Alignment.ALIGN_NORMAL, 1f, 0f, true).lineCount)
    }

    @Test
    fun the_builder_lays_out_like_the_constructor() {
        val text = "word ".repeat(50)
        val built = StaticLayout.Builder.obtain(text, 0, text.length, paint(), 500).setAlignment(Layout.Alignment.ALIGN_NORMAL).setIncludePad(true).build()
        assertEquals(StaticLayout(text, paint(), 500, Layout.Alignment.ALIGN_NORMAL, 1f, 0f, true).height, built.height)
    }

    @Test
    fun drawing_puts_ink_where_the_canvas_was_moved_to() {
        val layout = StaticLayout("Hello world", paint(40f), 400, Layout.Alignment.ALIGN_NORMAL, 1f, 0f, true)
        val bitmap = Bitmap.createBitmap(500, 200, Bitmap.Config.ARGB_8888)
        Canvas(bitmap).apply {
            drawColor(0xffffffff.toInt())
            save()
            translate(100f, 50f)
            layout.draw(this)
            restore()
        }
        fun inked(x0: Int, x1: Int, y0: Int, y1: Int) = (x0 until x1).any { x -> (y0 until y1).any { y -> bitmap.getPixel(x, y) != 0xffffffff.toInt() } }
        assertTrue(inked(100, 500, 50, 50 + layout.height), "no text drawn")
        assertFalse(inked(0, 100, 0, 200), "ink left of where the canvas was moved to")
        assertFalse(inked(0, 500, 0, 50), "ink above where the canvas was moved to")
    }

    @Test
    fun html_becomes_plain_text_with_its_line_breaks() {
        assertEquals("a&b\nc", Html.fromHtml("<b>a</b>&amp;b<br>c", Html.FROM_HTML_MODE_LEGACY).toString())
        assertEquals("&lt;i&gt; &amp;", Html.escapeHtml("<i> &"))
    }

    @Test
    fun paints_know_which_characters_their_font_has_and_copies_keep_settings() {
        val p = paint(36f).apply { typeface = Typeface.DEFAULT_BOLD }
        assertTrue(p.hasGlyph("A"))
        assertFalse(p.hasGlyph(""))
        val copy = TextPaint(p)
        assertEquals(36f, copy.textSize)
        assertEquals(Typeface.DEFAULT_BOLD, copy.typeface)
    }

    @Test
    fun spans_that_change_the_font_are_kept_on_the_text() {
        class FontSpan : MetricAffectingSpan() {
            override fun updateMeasureState(paint: TextPaint) { paint.typeface = Typeface.MONOSPACE }
            override fun updateDrawState(paint: TextPaint) { paint.typeface = Typeface.MONOSPACE }
        }
        val text = SpannableString("abc")
        text.setSpan(FontSpan(), 1, 2, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
        assertEquals(1, text.getSpans(0, 3, MetricAffectingSpan::class.java).size)
        assertEquals(1, StaticLayout(text, paint(), 500, Layout.Alignment.ALIGN_NORMAL, 1f, 0f, true).lineCount)
    }
}
