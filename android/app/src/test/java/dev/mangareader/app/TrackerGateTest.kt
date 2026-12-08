package dev.mangareader.app

import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TrackerGateTest {
    /** A client that never leaves the process: it answers from [make] and remembers what it was asked. */
    private class Fake(val make: (okhttp3.Request) -> Response) {
        var seen: okhttp3.Request? = null
        var sentBody: String? = null
        val client: OkHttpClient = OkHttpClient.Builder().addInterceptor(Interceptor { chain ->
            val r = chain.request()
            seen = r
            sentBody = r.body?.let { b -> okio.Buffer().also { b.writeTo(it) }.readUtf8() }
            make(r)
        }).build()
    }

    private fun reply(r: okhttp3.Request, code: Int, body: String, vararg headers: Pair<String, String>): Response =
        Response.Builder().request(r).protocol(Protocol.HTTP_1_1).code(code).message("x")
            .apply { headers.forEach { (k, v) -> header(k, v) } }
            .body(body.toResponseBody("application/json".toMediaType())).build()

    @Test fun anAnswerCarriesStatusWaitAndBody() {
        val f = Fake { r -> reply(r, 429, "{\"a\":1}", "Retry-After" to "7") }
        val a = JSONObject(TrackerGateCore.answer(f.client, "GET", "http://host.invalid/x?k=1", "{\"X-Api-Key\":\"v\"}", null))
        assertEquals(429, a.getInt("status"))
        assertEquals(7, a.getInt("retry_after"))
        assertEquals("{\"a\":1}", a.getString("body"))
        assertEquals("v", f.seen!!.header("X-Api-Key"))
        assertEquals("GET", f.seen!!.method)
        // A reply with no wait says so with a null, not a number.
        val g = Fake { r -> reply(r, 200, "ok") }
        val b = JSONObject(TrackerGateCore.answer(g.client, "POST", "http://host.invalid/y", "{\"Content-Type\":\"application/json\"}", "{\"q\":2}"))
        assertTrue(b.isNull("retry_after"))
        assertEquals("{\"q\":2}", g.sentBody)
        assertEquals("POST", g.seen!!.method)
        assertTrue(g.seen!!.body!!.contentType().toString().startsWith("application/json"))
    }

    @Test fun aMissingSourceSaysTheExtensionIsNotAvailable() {
        val a = JSONObject(TrackerGateCore.answer(null, "GET", "http://host.invalid/x", "{}", null))
        assertEquals("extension not available", a.getString("error"))
        assertFalse(a.has("status"))
        // The address never appears in a refusal either.
        val boom = Fake { throw java.io.IOException("could not connect to http://host.invalid/secret?key=abc") }
        val e = JSONObject(TrackerGateCore.answer(boom.client, "GET", "http://host.invalid/secret?key=abc", "{}", null))
        assertTrue(e.has("error"))
        assertFalse(e.toString().contains("abc"))
        assertFalse(e.toString().contains("host.invalid"))
    }

    @Test fun aSettingIsReadFromTheSourcesOwnPreferences() {
        assertEquals("source_42", TrackerGateCore.prefsName(42))
        val saved = mapOf("APIKEY" to "k-1")
        assertEquals("k-1", TrackerGateCore.setting({ saved[it] }, "APIKEY"))
        assertNull(TrackerGateCore.setting({ saved[it] }, "APIURL"))
        assertNull(TrackerGateCore.setting(null, "APIKEY"))
        assertNull(TrackerGateCore.setting({ "" }, "APIKEY"))
    }

    @Test fun theRequestHasThirtySecondsInAll() {
        assertEquals(30L, TrackerGateCore.LIMIT_S)
        val f = Fake { r -> reply(r, 200, "") }
        assertEquals(30_000, TrackerGateCore.limited(f.client).callTimeoutMillis)
    }
}
