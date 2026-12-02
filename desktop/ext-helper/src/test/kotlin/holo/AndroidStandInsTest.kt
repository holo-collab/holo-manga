package holo

import android.net.Uri
import android.util.Base64
import kotlin.test.Test
import kotlin.test.assertContentEquals
import kotlin.test.assertEquals

/** The Android behaviour extensions count on, as the desktop stand-ins give it. */
class AndroidStandInsTest {
    @Test
    fun base64_default_ends_with_a_line_break_and_no_wrap_does_not() {
        assertEquals("aGk=\n", Base64.encodeToString("hi".toByteArray(), Base64.DEFAULT))
        assertEquals("aGk=", Base64.encodeToString("hi".toByteArray(), Base64.NO_WRAP))
    }

    @Test
    fun base64_url_safe_without_padding() {
        val bytes = byteArrayOf(0xfb.toByte(), 0xff.toByte())
        assertEquals("-_8", Base64.encodeToString(bytes, Base64.URL_SAFE or Base64.NO_PADDING or Base64.NO_WRAP))
    }

    @Test
    fun base64_decoding_forgives_missing_padding_line_breaks_and_either_alphabet() {
        assertContentEquals("hi".toByteArray(), Base64.decode("aGk", Base64.DEFAULT))
        assertContentEquals("hello world".toByteArray(), Base64.decode("aGVsbG8g\nd29ybGQ=", Base64.DEFAULT))
        assertContentEquals(byteArrayOf(0xfb.toByte(), 0xff.toByte()), Base64.decode("+/8=", Base64.URL_SAFE))
    }

    @Test
    fun uri_reads_the_parts_extensions_ask_for() {
        val u = Uri.parse("https://animepahe.pw/play/abc/def?q=1&r=a%20b")
        assertEquals("animepahe.pw", u.host)
        assertEquals(listOf("play", "abc", "def"), u.pathSegments)
        assertEquals("def", u.lastPathSegment)
        assertEquals("a b", u.getQueryParameter("r"))
    }

    @Test
    fun uri_builder_adds_encoded_parts() {
        val u = Uri.parse("https://site.org/search").buildUpon().appendPath("all items").appendQueryParameter("q", "a b&c").build()
        assertEquals("https://site.org/search/all%20items?q=a%20b%26c", u.toString())
    }

    @Test
    fun build_has_the_phone_details_extensions_read() {
        val fields = listOf("ID", "BRAND", "DEVICE", "MODEL", "MANUFACTURER", "PRODUCT", "FINGERPRINT", "HARDWARE", "DISPLAY", "TAGS", "TYPE", "USER", "HOST", "BOARD", "BOOTLOADER")
        for (f in fields) assertEquals(true, android.os.Build::class.java.getField(f).get(null)?.toString()?.isNotEmpty(), f)
        for (f in listOf("RELEASE", "INCREMENTAL", "CODENAME")) assertEquals(true, android.os.Build.VERSION::class.java.getField(f).get(null)?.toString()?.isNotEmpty(), f)
        assertEquals(35, android.os.Build.VERSION.SDK_INT)
    }

    @Test
    fun a_view_runs_posted_work_on_the_main_thread() {
        val ran = java.util.concurrent.ArrayBlockingQueue<Thread>(1)
        android.widget.EditText().post { ran.add(Thread.currentThread()) }
        assertEquals(android.os.Looper.getMainLooper().thread, ran.poll(5, java.util.concurrent.TimeUnit.SECONDS))
    }

    @Test
    fun settings_text_boxes_take_the_calls_extension_dialogs_make() {
        val box = android.widget.EditText()
        box.setText("abc")
        box.selectAll()
        box.setHorizontallyScrolling(true)
        assertEquals("abc", box.text.toString())
    }

    @Test
    fun lru_cache_drops_the_least_recently_used_by_size() {
        val evicted = mutableListOf<String>()
        val cache = object : android.util.LruCache<String, String>(5) {
            override fun sizeOf(key: String, value: String) = value.length
            override fun entryRemoved(evicted0: Boolean, key: String, old: String, new: String?) { if (evicted0) evicted += key }
        }
        cache.put("a", "11")
        cache.put("b", "22")
        cache.get("a")
        cache.put("c", "33")
        assertEquals(listOf("b"), evicted)
        assertEquals(null, cache.get("b"))
        assertEquals("11", cache.get("a"))
        assertEquals(4, cache.size())
    }

    @Test
    fun lru_cache_makes_missing_values_with_create() {
        val cache = object : android.util.LruCache<Int, String>(10) {
            override fun create(key: Int) = "made $key"
        }
        assertEquals("made 3", cache.get(3))
        assertEquals(1, cache.size())
    }
}
