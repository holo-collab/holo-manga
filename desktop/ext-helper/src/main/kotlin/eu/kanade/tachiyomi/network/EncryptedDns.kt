package eu.kanade.tachiyomi.network

import okhttp3.Dns
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.dnsoverhttps.DnsOverHttps
import java.net.InetAddress
import java.net.UnknownHostException

/**
 * Looks addresses up over encrypted DNS (Cloudflare), so a network that answers plain
 * lookups with its own block page can't send extensions there. Falls back to the
 * system's lookup if the encrypted one can't be reached.
 */
object EncryptedDns {
    private val cloudflare: Dns by lazy {
        DnsOverHttps.Builder()
            .client(OkHttpClient())
            .url("https://cloudflare-dns.com/dns-query".toHttpUrl())
            .bootstrapDnsHosts(
                InetAddress.getByName("1.1.1.1"),
                InetAddress.getByName("1.0.0.1"),
                InetAddress.getByName("2606:4700:4700::1111"),
                InetAddress.getByName("2606:4700:4700::1001"),
            )
            .build()
    }

    val dns = object : Dns {
        override fun lookup(hostname: String): List<InetAddress> = try {
            cloudflare.lookup(hostname)
        } catch (e: UnknownHostException) {
            Dns.SYSTEM.lookup(hostname)
        }
    }
}
