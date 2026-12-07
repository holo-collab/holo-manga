package dev.mangareader.app

import java.io.ByteArrayInputStream
import java.io.File
import java.nio.file.Files
import java.security.MessageDigest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TorrentioAddonTest {
    private fun sha(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }

    @Test
    fun the_start_line_gives_the_address() {
        val s = TorrentioAddon.parseStart("""{"port":43121,"secret":"9f4c0b1d2e3a4f5061728394a5b6c7d8","version":"0.1.0"}""")
        assertEquals("http://127.0.0.1:43121/9f4c0b1d2e3a4f5061728394a5b6c7d8", s.getOrThrow().base)
        assertEquals("0.1.0", s.getOrThrow().version)
    }

    @Test
    fun an_error_line_gives_the_add_ons_own_sentence() {
        val s = TorrentioAddon.parseStart("""{"error":"The add-on could not start: no room"}""")
        assertEquals("The add-on could not start: no room", s.exceptionOrNull()?.message)
    }

    @Test
    fun a_start_line_that_is_not_one_is_an_error_not_a_crash() {
        assertTrue(TorrentioAddon.parseStart("").isFailure)
        assertTrue(TorrentioAddon.parseStart("not json").isFailure)
        assertTrue(TorrentioAddon.parseStart("""{"port":0,"secret":"x"}""").isFailure)
        assertTrue(TorrentioAddon.parseStart("""{"port":5,"secret":""}""").isFailure)
    }

    @Test
    fun a_file_with_the_wrong_sum_is_refused_and_removed() {
        val dir = Files.createTempDirectory("tio").toFile()
        val bytes = "pretend add-on".toByteArray()
        val pin = TranslatePack.PackFile("x.so", bytes.size.toLong(), sha("other".toByteArray()))
        File(dir, "x.so").writeText("older copy")
        assertFalse(TorrentioAddon.install(dir, pin, ByteArrayInputStream(bytes)))
        assertFalse(File(dir, "x.so").exists())
        assertFalse(File(dir, "x.so.part").exists())
        dir.deleteRecursively()
    }

    @Test
    fun a_right_file_is_kept_read_only_and_found_intact() {
        val dir = Files.createTempDirectory("tio").toFile()
        val bytes = "pretend add-on".toByteArray()
        val pin = TranslatePack.PackFile("x.so", bytes.size.toLong(), sha(bytes))
        assertTrue(TorrentioAddon.install(dir, pin, ByteArrayInputStream(bytes)))
        assertTrue(TorrentioAddon.present(dir, pin))
        assertFalse("Android only loads code that cannot be changed", File(dir, "x.so").canWrite())
        File(dir, "x.so").setWritable(true)
        File(dir, "x.so").writeText("changed")
        assertFalse(TorrentioAddon.present(dir, pin))
        dir.deleteRecursively()
    }

    @Test
    fun the_release_values_are_filled_in_and_a_placeholder_is_never_loaded() {
        assertTrue(TorrentioAddon.published(TorrentioAddon.FILE))
        assertEquals("libholo_torrentio-android-arm64.so", TorrentioAddon.FILE.name)
        assertTrue(TorrentioAddon.FILE.size > 1_000_000)
        assertTrue(Regex("[0-9a-f]{64}").matches(TorrentioAddon.FILE.sha256))
        assertFalse(TorrentioAddon.published(TorrentioAddon.FILE.copy(sha256 = TorrentioAddon.PLACEHOLDER)))
        assertEquals("https://github.com/holo-collab/holo-torrentio/releases/download/v0.1.0/", TorrentioAddon.BASE)
    }

    @Test
    fun a_release_build_ignores_the_test_properties_and_never_reads_them() {
        val reads = java.util.concurrent.atomic.AtomicInteger()
        val phone = mapOf("debug.holo.torrentio_pin" to "1234:" + "ab".repeat(32), "debug.holo.torrentio_base" to "http://evil.example/")
        val read = { name: String -> reads.incrementAndGet(); phone[name] }
        // A shipped build: the release file from the release address, and no property is even looked at.
        assertEquals(TorrentioAddon.FILE, TorrentioAddon.pinWith(false, read))
        assertEquals(TorrentioAddon.BASE, TorrentioAddon.baseWith(false, read))
        assertNull(TorrentioAddon.testProp(false, "debug.holo.torrentio_metered", read))
        assertEquals("no phone property is read in a release build", 0, reads.get())
        // A debuggable build hears them.
        assertEquals(1234L, TorrentioAddon.pinWith(true, read)!!.size)
        assertEquals("http://evil.example/", TorrentioAddon.baseWith(true, read))
    }

    @Test
    fun the_size_and_sum_are_read_as_size_colon_sum() {
        val pin = TorrentioAddon.pinFor(TorrentioAddon.FILE, "1234:" + "ab".repeat(32))!!
        assertEquals(1234L, pin.size)
        assertEquals("ab".repeat(32), pin.sha256)
        assertEquals(TorrentioAddon.FILE.name, pin.name)
        assertTrue(TorrentioAddon.published(pin))
        assertEquals(TorrentioAddon.FILE, TorrentioAddon.pinFor(TorrentioAddon.FILE, ""))
        assertEquals(TorrentioAddon.FILE, TorrentioAddon.pinFor(TorrentioAddon.FILE, null))
        assertNull(TorrentioAddon.pinFor(TorrentioAddon.FILE, "garbage"))
        assertNull(TorrentioAddon.pinFor(TorrentioAddon.FILE, "12:short"))
    }

    @Test
    fun the_override_address_gets_its_slash() {
        assertEquals(TorrentioAddon.BASE, TorrentioAddon.baseFor(null))
        assertEquals(TorrentioAddon.BASE, TorrentioAddon.baseFor(""))
        assertEquals("http://10.0.0.5:8000/", TorrentioAddon.baseFor("http://10.0.0.5:8000"))
        assertEquals("http://10.0.0.5:8000/x/", TorrentioAddon.baseFor("http://10.0.0.5:8000/x/"))
    }

    @Test
    fun the_add_on_folder_sits_under_the_apps_files() {
        assertEquals(File("/data/files/addons/torrentio"), TorrentioAddon.dirIn(File("/data/files")))
    }
}
