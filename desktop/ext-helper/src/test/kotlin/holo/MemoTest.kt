package holo

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import mihon.core.common.extensions.EMPTY
import org.json.JSONObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** The extra data ("memo") extensions keep with titles and chapters, on its way to the app and back. */
class MemoTest {
    @Test
    fun a_memo_goes_out_as_json_and_comes_back_the_same() {
        val memo = buildJsonObject { put("slug", "one-abc"); put("id", 7); put("nested", buildJsonObject { put("x", true) }) }
        val sent = memoJson(memo)!!
        assertEquals("one-abc", sent.getString("slug"))
        assertEquals(memo, memoFrom(JSONObject().put("memo", sent)))
    }

    @Test
    fun no_memo_sends_nothing_and_a_missing_one_comes_back_empty() {
        assertNull(memoJson(JsonObject.EMPTY))
        assertEquals(JsonObject.EMPTY, memoFrom(JSONObject().put("url", "/x")))
    }

    @Test
    fun listed_titles_carry_their_memo() {
        val m = eu.kanade.tachiyomi.source.model.SManga.create().apply { url = "/s/1"; title = "One"; memo = JsonObject(mapOf("slug" to JsonPrimitive("a"))) }
        assertEquals("a", mangaJson(m).getJSONObject("memo").getString("slug"))
        val plain = eu.kanade.tachiyomi.source.model.SManga.create().apply { url = "/s/2"; title = "Two" }
        assertTrue(!mangaJson(plain).has("memo"))
    }

    @Test
    fun the_helper_looks_like_an_android_phone_to_code_that_asks_java_for_its_web_identity() {
        Host.APP
        assertTrue(System.getProperty("http.agent").orEmpty().startsWith("Dalvik/2.1.0 (Linux; U; Android"))
    }
}
