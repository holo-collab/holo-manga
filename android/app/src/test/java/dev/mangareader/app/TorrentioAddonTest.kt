package dev.mangareader.app

import java.io.ByteArrayInputStream
import java.io.File
import java.nio.file.Files
import java.security.MessageDigest
import org.json.JSONObject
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

    // ---- the source ----

    private fun planFor(bytes: ByteArray, sum: String = sha(bytes), learn: String? = "") =
        JSONObject().put("mode", "list").put("name", "the-file").put("size", bytes.size).put("sha256", sum).put("version", "0.2.0").put("learn", learn ?: JSONObject.NULL).toString()

    private fun run(
        dir: File,
        source: String,
        asked: MutableList<String>,
        plan: String,
        served: ByteArray,
        learnt: MutableList<Pair<String, String>> = mutableListOf(),
        old: () -> Pair<Boolean, String> = { error("the old way must not run") },
    ) = TorrentioAddon.downloadFrom(
        dir, source, "", java.util.concurrent.atomic.AtomicBoolean(false), { _, _ -> }, { s, k -> learnt.add(s to k) },
        small = { url, _ -> asked.add(url); TorrentioAddon.Small(0, "x".toByteArray()) },
        plan = { _, _, _, _, _, _, _, _ -> plan },
        open = { url -> asked.add(url); ByteArrayInputStream(served) },
        old = old,
    )

    @Test
    fun the_addresses_come_from_the_source_the_core_gave() {
        assertEquals("https://github.com/someone/else/releases/latest/download/addon.json", TorrentioAddon.releaseUrl("someone/else", "addon.json"))
        for (source in listOf("holo-collab/holo-torrentio", "someone/else")) {
            val dir = Files.createTempDirectory("tio").toFile()
            val asked = mutableListOf<String>()
            val body = "the add-on".toByteArray()
            val (ok, _) = run(dir, source, asked, planFor(body), body)
            assertTrue(ok)
            assertTrue(asked.toString(), asked.all { it.startsWith("https://github.com/$source/releases/latest/download/") })
            assertTrue(asked.contains("https://github.com/$source/releases/latest/download/addon.json"))
            assertTrue(asked.contains("https://github.com/$source/releases/latest/download/the-file"))
            dir.deleteRecursively()
        }
    }

    @Test
    fun a_file_that_matches_its_list_is_kept_and_remembered() {
        val dir = Files.createTempDirectory("tio").toFile()
        val body = "the add-on".toByteArray()
        val learnt = mutableListOf<Pair<String, String>>()
        assertTrue(run(dir, "a/b", mutableListOf(), planFor(body), body, learnt).first)
        val pin = TorrentioAddon.installedPin(dir, TorrentioAddon.FILE)
        assertEquals(body.size.toLong(), pin.size)
        assertEquals(sha(body), pin.sha256)
        assertTrue(TorrentioAddon.present(dir, pin))
        assertEquals(listOf("a/b" to ""), learnt)
        dir.deleteRecursively()
    }

    @Test
    fun a_file_that_does_not_match_its_list_is_refused_and_nothing_is_kept() {
        val dir = Files.createTempDirectory("tio").toFile()
        val body = "the add-on".toByteArray()
        for ((plan, served) in listOf(planFor(body, sha("other".toByteArray())) to body, planFor(body) to "the add-oN".toByteArray(), planFor(body) to "short".toByteArray())) {
            val (ok, _) = run(dir, "a/b", mutableListOf(), plan, served)
            assertFalse(ok)
            assertFalse(File(dir, TorrentioAddon.FILE.name).exists())
            assertFalse(File(dir, "installed.json").exists())
        }
        dir.deleteRecursively()
    }

    @Test
    fun a_refusal_from_the_shared_decision_is_passed_on_and_the_old_way_runs_only_when_it_says_so() {
        val dir = Files.createTempDirectory("tio").toFile()
        val (ok, msg) = run(dir, "a/b", mutableListOf(), """{"error":"That page has no add-on list. Check the address."}""", ByteArray(0))
        assertFalse(ok)
        assertEquals("That page has no add-on list. Check the address.", msg)
        var ran = 0
        val r = run(dir, "holo-collab/holo-torrentio", mutableListOf(), """{"mode":"old"}""", ByteArray(0), old = { ran++; true to "The add-on is ready" })
        assertTrue(r.first)
        assertEquals(1, ran)
        dir.deleteRecursively()
    }

    @Test
    fun without_a_record_the_old_pins_apply() {
        val dir = Files.createTempDirectory("tio").toFile()
        assertEquals(TorrentioAddon.FILE, TorrentioAddon.installedPin(dir, TorrentioAddon.FILE))
        File(dir, "installed.json").writeText("junk")
        assertEquals(TorrentioAddon.FILE, TorrentioAddon.installedPin(dir, TorrentioAddon.FILE))
        dir.deleteRecursively()
    }

    // ---- the tester's address serves the list and the file too ----

    private fun runWith(
        dir: File,
        source: String,
        asked: MutableList<String>,
        plan: String,
        served: ByteArray,
        base: String?,
        keep: (() -> Unit)? = null,
    ) = TorrentioAddon.downloadFrom(
        dir, source, "", java.util.concurrent.atomic.AtomicBoolean(false), { _, _ -> }, { _, _ -> },
        small = { url, _ -> asked.add(url); TorrentioAddon.Small(0, "x".toByteArray()) },
        plan = { _, _, _, _, _, _, _, _ -> plan },
        open = { url -> asked.add(url); ByteArrayInputStream(served) },
        old = { error("the old way must not run") },
        urlOf = { src, name -> TorrentioAddon.urlFor(src, name, base) },
        beforeSwap = keep,
    )

    @Test
    fun the_testers_address_gives_the_list_the_key_the_signature_and_the_file() {
        val dir = Files.createTempDirectory("tio").toFile()
        val asked = mutableListOf<String>()
        val body = "the add-on".toByteArray()
        assertTrue(runWith(dir, "holo-collab/holo-torrentio", asked, planFor(body), body, "http://127.0.0.1:8765/").first)
        assertEquals(listOf("addon.json", "addon.json.sig", "addon.pub", "the-file").map { "http://127.0.0.1:8765/$it" }, asked)
        dir.deleteRecursively()
    }

    @Test
    fun without_the_testers_address_everything_comes_from_the_sources_release() {
        assertEquals("https://github.com/a/b/releases/latest/download/addon.json", TorrentioAddon.urlFor("a/b", "addon.json", null))
        assertEquals("https://github.com/a/b/releases/latest/download/addon.json", TorrentioAddon.urlFor("a/b", "addon.json", ""))
        assertEquals("http://h:1/x/addon.json", TorrentioAddon.urlFor("a/b", "addon.json", "http://h:1/x"))
    }

    @Test
    fun a_release_build_never_hears_the_testers_address() {
        val read = { _: String -> "http://evil.example/" }
        assertNull(TorrentioAddon.testBase(false, read))
        assertEquals("http://evil.example/", TorrentioAddon.testBase(true, read))
        assertNull(TorrentioAddon.testBase(true) { "" })
    }

    // ---- an update ----

    @Test
    fun the_installed_version_is_what_the_record_says_and_empty_when_none_was_kept() {
        val dir = Files.createTempDirectory("tio").toFile()
        assertEquals("", TorrentioAddon.installedVersion(dir))
        TorrentioAddon.writeRecord(dir, TorrentioAddon.FILE, "0.1.0", "a/b")
        assertEquals("0.1.0", TorrentioAddon.installedVersion(dir))
        File(dir, "installed.json").writeText("""{"size":5,"sha256":"${"a".repeat(64)}"}""")
        assertEquals("", TorrentioAddon.installedVersion(dir))
        File(dir, "installed.json").writeText("junk")
        assertEquals("", TorrentioAddon.installedVersion(dir))
        dir.deleteRecursively()
    }

    private fun installed(dir: File, version: String, body: ByteArray) {
        assertTrue(run(dir, "a/b", mutableListOf(), planFor(body).replace("0.2.0", version), body).first)
        File(dir, "data").mkdirs()
        File(dir, "data/settings.json").writeText("mine")
    }

    @Test
    fun an_update_swaps_the_file_records_the_version_and_leaves_the_data() {
        val dir = Files.createTempDirectory("tio").toFile()
        installed(dir, "0.1.0", "old program".toByteArray())
        val newBody = "new program!".toByteArray()
        var stopped = 0
        val (ok, _) = runWith(dir, "a/b", mutableListOf(), planFor(newBody), newBody, null) { stopped++ }
        assertTrue(ok)
        assertEquals(1, stopped)
        assertEquals("new program!", File(dir, TorrentioAddon.FILE.name).readText())
        assertEquals("0.2.0", TorrentioAddon.installedVersion(dir))
        assertEquals("mine", File(dir, "data/settings.json").readText())
        assertFalse(File(dir, TorrentioAddon.FILE.name + ".part").exists())
        assertTrue(TorrentioAddon.present(dir, TorrentioAddon.installedPin(dir, TorrentioAddon.FILE)))
        dir.deleteRecursively()
    }

    @Test
    fun a_damaged_update_changes_nothing_and_never_stops_the_running_add_on() {
        val dir = Files.createTempDirectory("tio").toFile()
        val old = "old program".toByteArray()
        installed(dir, "0.1.0", old)
        val newBody = "new program!".toByteArray()
        for ((plan, served) in listOf(planFor(newBody, sha("other".toByteArray())) to newBody, planFor(newBody) to "new program?".toByteArray(), planFor(newBody) to "short".toByteArray())) {
            var stopped = 0
            val (ok, _) = runWith(dir, "a/b", mutableListOf(), plan, served, null) { stopped++ }
            assertFalse(ok)
            assertEquals(0, stopped)
            assertEquals("old program", File(dir, TorrentioAddon.FILE.name).readText())
            assertEquals("0.1.0", TorrentioAddon.installedVersion(dir))
            assertEquals("mine", File(dir, "data/settings.json").readText())
            assertFalse(File(dir, TorrentioAddon.FILE.name + ".part").exists())
            assertTrue(TorrentioAddon.present(dir, TorrentioAddon.installedPin(dir, TorrentioAddon.FILE)))
        }
        dir.deleteRecursively()
    }
}
