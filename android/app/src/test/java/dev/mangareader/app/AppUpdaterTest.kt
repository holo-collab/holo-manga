package dev.mangareader.app

import okhttp3.OkHttpClient
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

class AppUpdaterTest {
    @get:Rule
    val tmp = TemporaryFolder()

    @Test
    fun url_allowlist_and_filename_checks_block_untrusted_inputs() {
        assertTrue(AppUpdater.isAllowedUrl("https://api.github.com/repos/holo-collab/holo-manga/releases/latest"))
        assertTrue(AppUpdater.isAllowedUrl("https://github.com/holo-collab/holo-manga/releases/download/v1.0.0/holo.apk"))
        assertTrue(AppUpdater.isAllowedUrl("https://objects.githubusercontent.com/some/path"))
        assertFalse(AppUpdater.isAllowedUrl("http://github.com/holo-collab/holo-manga"))
        assertFalse(AppUpdater.isAllowedUrl("https://evil.example.com/holo.apk"))
        assertTrue(AppUpdater.isAllowedUrl("http://127.0.0.1:8080/latest", allowLoopback = true))

        assertEquals("holo-manga.apk", AppUpdater.sanitizeFilename("holo-manga.apk"))
        assertNull(AppUpdater.sanitizeFilename(""))
        assertNull(AppUpdater.sanitizeFilename("../evil.apk"))
        assertNull(AppUpdater.sanitizeFilename("dir/app.apk"))
    }

    @Test
    fun checksum_parser_matches_standard_and_binary_formats() {
        val hash = "a".repeat(64)
        val txt = """
            # SHA256SUMS
            ${"b".repeat(64)}  holo-manga-linux-x64
            ${hash.uppercase()} *dist/holo-manga-arm64.apk
        """.trimIndent()
        assertEquals(hash, AppUpdater.parseSha256For(txt, "holo-manga-arm64.apk"))
        assertNull(AppUpdater.parseSha256For(txt, "missing.apk"))
    }

    @Test
    fun fetch_and_download_verify_sha256_and_cancel_over_loopback() {
        val payload = "apk-binary-test-payload".toByteArray()
        val digest = MessageDigest.getInstance("SHA-256").digest(payload).joinToString("") { "%02x".format(it) }
        val sums = "$digest  holo.apk\n".toByteArray()
        val releaseJson = """{"tag_name":"v1.0.0"}""".toByteArray()

        val server = ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))
        val t = thread {
            repeat(5) {
                server.accept().use { sock ->
                    val reader = sock.getInputStream().bufferedReader()
                    val reqLine = reader.readLine().orEmpty()
                    while (true) {
                        val l = reader.readLine() ?: break
                        if (l.isEmpty()) break
                    }
                    val path = reqLine.split(' ').getOrNull(1) ?: "/"
                    val (status, body) = when (path) {
                        "/missing" -> 404 to ByteArray(0)
                        "/latest" -> 200 to releaseJson
                        "/apk" -> 200 to payload
                        "/sums" -> 200 to sums
                        else -> 404 to ByteArray(0)
                    }
                    val out = sock.getOutputStream()
                    out.write("HTTP/1.1 $status OK\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n".toByteArray())
                    out.write(body)
                    out.flush()
                }
            }
        }

        val client = OkHttpClient.Builder().connectTimeout(5, TimeUnit.SECONDS).readTimeout(5, TimeUnit.SECONDS).build()
        val base = "http://127.0.0.1:${server.localPort}"

        assertEquals(AppUpdater.FetchResult.NotFound, AppUpdater.fetchReleaseJson(client, "$base/missing", "Holo Manga/1.0", allowLoopback = true))
        val okFetch = AppUpdater.fetchReleaseJson(client, "$base/latest", "Holo Manga/1.0", allowLoopback = true)
        assertTrue(okFetch is AppUpdater.FetchResult.Body && okFetch.json.contains("v1.0.0"))

        val stageDir = File(tmp.root, "app-update")
        val cancel = AtomicBoolean(false)
        val okDl = AppUpdater.downloadAndVerify(
            client, stageDir, "$base/apk", "holo.apk", payload.size.toLong(), "", "$base/sums", "Holo Manga/1.0", cancel, allowLoopback = true
        ) { _, _ -> }
        assertTrue(okDl is AppUpdater.DownloadResult.Saved)
        assertEquals(payload.toList(), File(stageDir, "holo.apk").readBytes().toList())

        val badDl = AppUpdater.downloadAndVerify(
            client, stageDir, "$base/apk", "holo.apk", payload.size.toLong(), "0".repeat(64), "", "Holo Manga/1.0", cancel, allowLoopback = true
        ) { _, _ -> }
        assertTrue(badDl is AppUpdater.DownloadResult.Error)
        assertFalse(File(stageDir, "holo.apk.part").exists())

        cancel.set(true)
        val cancelledDl = AppUpdater.downloadAndVerify(
            client, stageDir, "$base/apk", "holo.apk", payload.size.toLong(), "", "", "Holo Manga/1.0", cancel, allowLoopback = true
        ) { _, _ -> }
        assertEquals(AppUpdater.DownloadResult.Cancelled, cancelledDl)

        t.join(5000)
        server.close()
    }

    @Test
    fun download_resumes_with_range_206_and_verifies_full_sha256() {
        val payload = "0123456789abcdef-rest-of-android-apk-payload-bytes".toByteArray()
        val split = 16
        val digest = MessageDigest.getInstance("SHA-256").digest(payload).joinToString("") { "%02x".format(it) }

        val server = ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))
        val sawRange = AtomicBoolean(false)
        val t = thread {
            // Request 1: advertise full size, close after first chunk.
            server.accept().use { sock ->
                val reader = sock.getInputStream().bufferedReader()
                while (true) {
                    val l = reader.readLine() ?: break
                    if (l.isEmpty()) break
                }
                val out = sock.getOutputStream()
                out.write("HTTP/1.1 200 OK\r\nContent-Length: ${payload.size}\r\nConnection: close\r\n\r\n".toByteArray())
                out.write(payload, 0, split)
                out.flush()
            }
            // Request 2: resume with Range header.
            server.accept().use { sock ->
                val reader = sock.getInputStream().bufferedReader()
                while (true) {
                    val l = reader.readLine() ?: break
                    if (l.isEmpty()) break
                    if (l.lowercase().startsWith("range: bytes=$split-")) {
                        sawRange.set(true)
                    }
                }
                val remLen = payload.size - split
                val out = sock.getOutputStream()
                out.write(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: $remLen\r\nContent-Range: bytes $split-${payload.size - 1}/${payload.size}\r\nConnection: close\r\n\r\n"
                        .toByteArray()
                )
                out.write(payload, split, remLen)
                out.flush()
            }
        }

        val client = OkHttpClient.Builder().connectTimeout(5, TimeUnit.SECONDS).readTimeout(5, TimeUnit.SECONDS).build()
        val stageDir = File(tmp.root, "resume-update")
        val cancel = AtomicBoolean(false)
        val res = AppUpdater.downloadAndVerify(
            client,
            stageDir,
            "http://127.0.0.1:${server.localPort}/apk",
            "holo.apk",
            payload.size.toLong(),
            digest,
            "",
            "Holo Manga/1.0",
            cancel,
            allowLoopback = true,
        ) { _, _ -> }
        t.join(5000)
        server.close()

        assertTrue("expected Range resume header", sawRange.get())
        assertTrue("expected Saved, got $res", res is AppUpdater.DownloadResult.Saved)
        assertEquals(payload.toList(), File(stageDir, "holo.apk").readBytes().toList())
    }
}
