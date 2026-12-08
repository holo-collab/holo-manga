package holo

import dev.mangareader.app.TrackerGateCore
import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import org.json.JSONObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

class TrackGateTest {
    private fun client(code: Int, body: String, wait: String? = null): OkHttpClient = OkHttpClient.Builder().addInterceptor(Interceptor { chain ->
        Response.Builder().request(chain.request()).protocol(Protocol.HTTP_1_1).code(code).message("x")
            .apply { if (wait != null) header("Retry-After", wait) }
            .body(body.toResponseBody("application/json".toMediaType())).build()
    }).build()

    @Test
    fun trackRequestUsesTheSourcesClient() {
        val out = JSONObject(trackRequest(client(200, "{\"ok\":1}", "3"), JSONObject().put("method", "GET").put("url", "http://host.invalid/a").put("headers", "{}")))
        assertEquals(200, out.getInt("status"))
        assertEquals(3, out.getInt("retry_after"))
        assertEquals("{\"ok\":1}", out.getString("body"))
        // No loaded source: the plain words, no status.
        val none = JSONObject(trackRequest(null, JSONObject().put("method", "GET").put("url", "http://host.invalid/a").put("headers", "{}")))
        assertEquals("extension not available", none.getString("error"))
    }

    @Test
    fun trackSettingReadsTheSourcesPrefs() {
        assertEquals("source_7", TrackerGateCore.prefsName(7))
        val saved = mapOf("APIURL" to "http://kavita.invalid")
        assertEquals("http://kavita.invalid", trackSetting({ saved[it] }, JSONObject().put("key", "APIURL")).getString("value"))
        assertTrue(trackSetting({ saved[it] }, JSONObject().put("key", "APIKEY")).isNull("value"))
        assertTrue(trackSetting(null, JSONObject().put("key", "APIKEY")).isNull("value"))
    }
}
