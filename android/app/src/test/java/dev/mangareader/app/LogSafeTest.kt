package dev.mangareader.app

import java.io.File
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LogSafeTest {
    private val secret = "9f4c0b1d2e3a4f5061728394a5b6c7d8"
    private val link = "https://torrentio.strem.fun/realdebrid=KEY123SECRET/manifest.json"

    @Test
    fun an_address_is_logged_without_its_secret_or_path() {
        val s = LogSafe.address("http://127.0.0.1:43121/$secret/stream/a/1/x.mkv?t=abc")
        assertFalse(s, s.contains(secret) || s.contains("abc") || s.contains("x.mkv"))
        assertTrue(s, s.contains("127.0.0.1"))
        val e = LogSafe.address("https://cdn.example.com/v/KEYKEY/index.m3u8?sig=zzz")
        assertFalse(e, e.contains("KEYKEY") || e.contains("zzz"))
    }

    @Test
    fun an_address_ending_is_logged_but_never_a_long_path_piece() {
        org.junit.Assert.assertEquals(".m3u8", LogSafe.ending("https://cdn.example.com/v/KEYKEY/index.m3u8?sig=zzz"))
        org.junit.Assert.assertEquals(".mp4", LogSafe.ending("https://cdn.example.com/a/b.mp4"))
        org.junit.Assert.assertEquals("no ending", LogSafe.ending("https://cdn.example.com/v/9f4c0b1d2e3a4f5061728394a5b6c7d8"))
        org.junit.Assert.assertEquals("no ending", LogSafe.ending("https://cdn.example.com/watch.token.9f4c0b1d2e3a4f50"))
    }

    @Test
    fun settings_are_logged_by_name_only() {
        val s = LogSafe.settingsKeys("""{"mobile_data":true,"store_limit_bytes":5000000000,"torrentio_base":"$link","up_limit_bps":500000}""")
        assertFalse(s, s.contains("KEY123SECRET") || s.contains("torrentio.strem.fun") || s.contains("5000000000"))
        assertTrue(s, s.contains("torrentio_base") && s.contains("mobile_data"))
        assertFalse(LogSafe.settingsKeys("not json").contains("not json"))
    }

    @Test
    fun the_start_line_log_has_no_secret() {
        val s = LogSafe.started(43121, "0.1.0")
        assertFalse(s.contains(secret) || s.contains(secret.take(4)))
    }

    /** No line of the add-on's code, the player or the window writes the secret, the link or a whole address to the log. */
    @Test
    fun no_log_line_names_a_secret_a_link_a_settings_text_or_an_address() {
        val dirs = listOf(File("src/main/java/dev/mangareader/app"), File("src/sideload/java/dev/mangareader/app"))
        val files = listOf("TorrentioAddon.kt", "TorrentioRoute.kt", "TorrentioClient.kt", "MainActivity.kt", "DebugHooks.kt")
        for (name in files) {
            val file = dirs.map { File(it, name) }.first { it.isFile }
            file.readLines().forEachIndexed { i, line ->
                if (!Regex("""\bLog\.[a-z]\(""").containsMatchIn(line)) return@forEachIndexed
                // The track names inside a file are not the add-on's: titles and languages only.
                if (line.contains("tracks in the file")) return@forEachIndexed
                if (name == "MainActivity.kt" && !line.contains("Torrentio") && !line.contains("\$json") && !line.contains("\$url")) return@forEachIndexed
                for (bad in listOf("secret", "\$json", "\$url", "\$base", "link")) {
                    assertFalse("$name:${i + 1}: $line", line.contains(bad) && !line.contains("LogSafe."))
                }
            }
        }
    }

    @Test
    fun the_add_ons_walk_is_not_a_hook_of_a_shipped_app() {
        assertFalse(DebugHooks.allowed("tiovideos:frieren", false))
        assertTrue(DebugHooks.allowed("tiovideos:frieren", true))
        assertTrue(DebugHooks.allowed("notify", false))
    }
}
