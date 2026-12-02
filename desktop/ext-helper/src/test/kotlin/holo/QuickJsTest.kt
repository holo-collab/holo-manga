package holo

import app.cash.quickjs.QuickJs
import org.json.JSONObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** The app's QuickJS answers, turned into the values Mihon's QuickJs gives extensions. */
class QuickJsTest {
    private fun decode(json: String) = QuickJs.decode(JSONObject("""{"value": $json}""").opt("value"))

    @Test
    fun whole_numbers_stay_integers_and_marked_fractions_are_doubles() {
        assertEquals(42, decode("42"))
        assertEquals(2.5, decode("""{"f": 2.5}"""))
    }

    @Test
    fun strings_and_true_or_false_pass_through_and_nothing_is_null() {
        assertEquals("ab", decode("\"ab\""))
        assertEquals(true, decode("true"))
        assertNull(decode("null"))
    }

    @Test
    fun arrays_become_object_arrays_all_the_way_down() {
        val a = decode("""["x", 1, [true, {"f": 0.5}]]""") as Array<*>
        assertEquals("x", a[0])
        assertEquals(1, a[1])
        assertEquals(listOf<Any?>(true, 0.5), (a[2] as Array<*>).toList())
    }
}
