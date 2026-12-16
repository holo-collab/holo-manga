package dev.mangareader.app

import okhttp3.Dns
import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertEquals as eq
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.net.InetAddress
import java.net.UnknownHostException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger

class SecureDnsTest {
    private val addr = listOf(InetAddress.getByAddress("site.example", byteArrayOf(10, 0, 0, 1)))

    private class Fake(val answer: List<InetAddress>?, val delayMs: Long = 0) : Dns {
        val calls = AtomicInteger()
        val names = java.util.Collections.synchronizedList(ArrayList<String>())
        override fun lookup(hostname: String): List<InetAddress> {
            calls.incrementAndGet()
            names.add(hostname)
            if (delayMs > 0) Thread.sleep(delayMs)
            return answer ?: throw UnknownHostException("Unable to resolve host \"$hostname\": No address associated with hostname")
        }
    }

    private fun dns(mode: SecureDnsMode, sys: Fake, sec: Fake, now: () -> Long = { 0L }, pauses: MutableList<Long> = ArrayList()) =
        FallbackDns({ mode }, sys, { sec }, now, { pauses.add(it) })

    @Test fun systemWorks_secureNeverAsked() {
        val sys = Fake(addr); val sec = Fake(addr)
        assertEquals(addr, dns(SecureDnsMode.FALLBACK, sys, sec).lookup("site.example"))
        assertEquals(0, sec.calls.get())
    }

    @Test fun systemFails_secureUsed() {
        val sys = Fake(null); val sec = Fake(addr)
        assertEquals(addr, dns(SecureDnsMode.FALLBACK, sys, sec).lookup("site.example"))
        assertEquals(1, sec.calls.get())
    }

    @Test fun bothFail_oneClearError_afterOneRetry() {
        val sys = Fake(null); val sec = Fake(null); val pauses = ArrayList<Long>()
        try {
            dns(SecureDnsMode.FALLBACK, sys, sec, pauses = pauses).lookup("site.example")
            fail("should throw")
        } catch (e: UnknownHostException) {
            assertTrue(e.message!!.contains("site.example"))
        }
        eq(2, sys.calls.get()); eq(2, sec.calls.get()); eq(1, pauses.size)
    }

    @Test fun retryRescuesASingleFailure() {
        var n = 0
        val flaky = Dns { h -> if (n++ == 0) throw UnknownHostException("x") else addr }
        val d = FallbackDns({ SecureDnsMode.OFF }, flaky, { Fake(null) }, { 0L }, {})
        assertEquals(addr, d.lookup("site.example"))
    }

    @Test fun off_neverCallsSecure() {
        val sys = Fake(null); val sec = Fake(addr)
        try { dns(SecureDnsMode.OFF, sys, sec).lookup("site.example"); fail() } catch (_: UnknownHostException) {}
        eq(0, sec.calls.get())
    }

    @Test fun always_neverCallsSystem() {
        val sys = Fake(addr); val sec = Fake(addr)
        assertEquals(addr, dns(SecureDnsMode.ALWAYS, sys, sec).lookup("site.example"))
        eq(0, sys.calls.get()); eq(1, sec.calls.get())
    }

    @Test fun cacheIsKeptUntilItsTimeLimit() {
        var t = 0L
        val sys = Fake(addr); val sec = Fake(addr)
        val d = dns(SecureDnsMode.FALLBACK, sys, sec, { t })
        d.lookup("site.example"); d.lookup("site.example")
        eq(1, sys.calls.get())
        t += 11 * 60_000L
        d.lookup("site.example")
        eq(2, sys.calls.get())
    }

    @Test fun changingTheSettingIgnoresOldAnswers() {
        var m = SecureDnsMode.FALLBACK
        val sys = Fake(addr); val sec = Fake(addr)
        val d = FallbackDns({ m }, sys, { sec }, { 0L }, {})
        d.lookup("site.example")
        m = SecureDnsMode.ALWAYS
        d.lookup("site.example")
        eq(1, sec.calls.get())
    }

    @Test fun twoHundredTitlesOnOneSite_oneLookup() {
        val sys = Fake(addr, delayMs = 30); val sec = Fake(addr)
        val d = dns(SecureDnsMode.FALLBACK, sys, sec)
        val pool = Executors.newFixedThreadPool(16)
        val done = CountDownLatch(200)
        repeat(200) { pool.execute { d.lookup("site.example"); done.countDown() } }
        assertTrue(done.await(20, java.util.concurrent.TimeUnit.SECONDS))
        pool.shutdownNow()
        eq(1, sys.calls.get())
    }

    @Test fun hostnameStillVerified() {
        // The lookup only supplies addresses (named for the host); the client keeps its normal checks.
        val d = FallbackDns({ SecureDnsMode.FALLBACK }, Fake(null), { Fake(addr) }, { 0L }, {})
        eq("site.example", d.lookup("site.example")[0].hostName)
        val plain = OkHttpClient.Builder().build()
        val ours = OkHttpClient.Builder().dns(d).build()
        assertSame(plain.hostnameVerifier.javaClass, ours.hostnameVerifier.javaClass)
        assertEquals(plain.certificatePinner, ours.certificatePinner)
    }

    // A carrier that answers a lookup with a block page's address: the lookup "works", the connection is refused.
    @Test fun distrustedHost_asksSecureFirst_inOnFailureMode() {
        val sys = Fake(addr); val sec = Fake(addr)
        val d = dns(SecureDnsMode.FALLBACK, sys, sec)
        d.lookup("site.example")
        eq(0, sec.calls.get())
        assertTrue(d.distrust("site.example"))
        d.lookup("site.example")
        eq(1, sec.calls.get())
        eq(1, sys.calls.get())
    }

    @Test fun distrustedHost_secureDown_fallsBackToSystem() {
        val sys = Fake(addr); val sec = Fake(null)
        val d = dns(SecureDnsMode.FALLBACK, sys, sec)
        d.lookup("site.example")
        d.distrust("site.example")
        assertEquals(addr, d.lookup("site.example"))
    }

    @Test fun distrust_isNotNeededWhenTheAnswerWasAlreadySecure() {
        val d = dns(SecureDnsMode.FALLBACK, Fake(null), Fake(addr))
        d.lookup("site.example")
        assertTrue(!d.distrust("site.example"))
        assertTrue(!dns(SecureDnsMode.ALWAYS, Fake(addr), Fake(addr)).also { it.lookup("site.example") }.distrust("site.example"))
        assertTrue(!dns(SecureDnsMode.OFF, Fake(addr), Fake(addr)).also { it.lookup("site.example") }.distrust("site.example"))
    }

    @Test fun distrust_endsWithItsTimeLimit() {
        var t = 0L
        val sys = Fake(addr); val sec = Fake(addr)
        val d = dns(SecureDnsMode.FALLBACK, sys, sec, { t })
        d.lookup("site.example"); d.distrust("site.example")
        t = 11 * 60_000L
        d.lookup("site.example")
        eq(0, sec.calls.get())
    }

    @Test fun refusedConnection_isRetriedOnceWithTheSecureAddress() {
        // 127.0.0.2 plays the block page (nothing listens), 127.0.0.1 the real site.
        val server = java.net.ServerSocket(0, 5, InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)))
        val port = server.localPort
        Thread {
            while (!server.isClosed) {
                try {
                    val c = server.accept()
                    c.getInputStream().read(ByteArray(2048))
                    c.getOutputStream().write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".toByteArray())
                    c.close()
                } catch (_: Exception) {}
            }
        }.start()
        try {
            val bad = listOf(InetAddress.getByAddress("site.example", byteArrayOf(127, 0, 0, 2)))
            val good = listOf(InetAddress.getByAddress("site.example", byteArrayOf(127, 0, 0, 1)))
            val d = dns(SecureDnsMode.FALLBACK, Fake(bad), Fake(good))
            val client = OkHttpClient.Builder().dns(d).addInterceptor(DnsDistrustInterceptor(d)).build()
            client.newCall(okhttp3.Request.Builder().url("http://site.example:$port/").build()).execute().use {
                eq(200, it.code)
            }
        } finally { server.close() }
    }

    @Test fun aBlockPage_isRecognisedByARefusedConnectionOrACertificateOrHandshakeError() {
        assertTrue(DnsDistrustInterceptor.shouldDistrust(java.net.ConnectException("refused")))
        assertTrue(DnsDistrustInterceptor.shouldDistrust(javax.net.ssl.SSLPeerUnverifiedException("Hostname site.example not verified")))
        assertTrue(DnsDistrustInterceptor.shouldDistrust(javax.net.ssl.SSLHandshakeException("Chain validation failed")))
        assertFalse(DnsDistrustInterceptor.shouldDistrust(java.net.SocketTimeoutException("timeout")))
        assertFalse(DnsDistrustInterceptor.shouldDistrust(java.net.UnknownHostException("x")))
        assertFalse(DnsDistrustInterceptor.shouldDistrust(java.io.IOException("reset")))
    }

    @Test fun demoteFirst_rotatesCachedAddressesToAvoidStalledEdgeIp() {
        val ip1 = InetAddress.getByAddress("edge.example", byteArrayOf(1, 1, 1, 1))
        val ip2 = InetAddress.getByAddress("edge.example", byteArrayOf(2, 2, 2, 2))
        val ip3 = InetAddress.getByAddress("edge.example", byteArrayOf(3, 3, 3, 3))
        val d = dns(SecureDnsMode.FALLBACK, Fake(listOf(ip1, ip2, ip3)), Fake(emptyList()))
        eq(listOf(ip1, ip2, ip3), d.lookup("edge.example"))
        assertTrue(d.demoteFirst("edge.example"))
        eq(listOf(ip2, ip3, ip1), d.lookup("edge.example"))
        assertTrue(d.demoteFirst("edge.example"))
        eq(listOf(ip3, ip1, ip2), d.lookup("edge.example"))
    }
}
