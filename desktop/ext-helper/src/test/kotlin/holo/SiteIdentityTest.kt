package holo

import com.sun.net.httpserver.HttpServer
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Request
import java.net.InetSocketAddress
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.test.Test
import kotlin.test.assertEquals

class SiteIdentityTest {
    @Test
    fun the_extension_s_own_steps_see_its_identity_and_the_site_gets_the_saved_one() {
        val sentToSite = CopyOnWriteArrayList<String>()
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        server.createContext("/") { ex ->
            sentToSite += ex.requestHeaders.getFirst("User-Agent")
            ex.sendResponseHeaders(200, 2)
            ex.responseBody.use { it.write("ok".toByteArray()) }
        }
        server.start()
        try {
            Host.agentFor.put("127.0.0.1", "WindowEngine/1.0")
            val seenByExtension = CopyOnWriteArrayList<String>()
            val extensionStep = Interceptor { chain ->
                seenByExtension += chain.request().header("User-Agent").orEmpty()
                chain.proceed(chain.request())
            }
            // The extension builds its client from the helper's, adding its own last step.
            val base = Net.build(OkHttpClient.Builder())
            val client = Net.build(base.newBuilder().addNetworkInterceptor(extensionStep))
            val request = Request.Builder().url("http://127.0.0.1:${server.address.port}/").header("User-Agent", "Chrome/134").build()
            client.newCall(request).execute().use { assertEquals("ok", it.body.string()) }
            assertEquals(listOf("Chrome/134"), seenByExtension)
            assertEquals(listOf("WindowEngine/1.0"), sentToSite)
            assertEquals(1, client.networkInterceptors.count { it === Net.siteIdentity }, "the saved identity is put in once")
        } finally {
            server.stop(0)
        }
    }
}
