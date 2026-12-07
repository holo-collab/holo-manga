package dev.mangareader.app

import java.io.ByteArrayInputStream
import java.io.File
import java.nio.file.Files
import java.security.MessageDigest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class TranslatePackTest {
    private fun tmp(): File = Files.createTempDirectory("tlpack").toFile()

    private fun sha(b: ByteArray) = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }

    @Test
    fun bad_file_is_removed() {
        val dir = tmp()
        val bytes = "real model".toByteArray()
        val f = TranslatePack.PackFile("sorter.tflite", bytes.size.toLong(), sha("other".toByteArray()))
        File(dir, "sorter.tflite").writeText("old copy")
        assertFalse(TranslatePack.install(dir, f, ByteArrayInputStream(bytes)))
        assertFalse(File(dir, "sorter.tflite").exists())
        assertFalse(File(dir, "sorter.tflite.part").exists())
        dir.deleteRecursively()
    }

    @Test
    fun short_file_is_removed() {
        val dir = tmp()
        val bytes = "real model".toByteArray()
        val f = TranslatePack.PackFile("sorter.tflite", bytes.size + 5L, sha(bytes))
        assertFalse(TranslatePack.install(dir, f, ByteArrayInputStream(bytes)))
        assertFalse(File(dir, "sorter.tflite").exists())
        dir.deleteRecursively()
    }

    @Test
    fun good_file_is_kept() {
        val dir = tmp()
        val bytes = "real model".toByteArray()
        val f = TranslatePack.PackFile("sorter.tflite", bytes.size.toLong(), sha(bytes))
        assertTrue(TranslatePack.install(dir, f, ByteArrayInputStream(bytes)))
        assertEquals("real model", File(dir, "sorter.tflite").readText())
        assertFalse(File(dir, "sorter.tflite.part").exists())
        assertTrue(TranslatePack.isIntact(dir, f))
        dir.deleteRecursively()
    }

    @Test
    fun half_pack_is_not_installed() {
        val dir = tmp()
        File(dir, "sorter.tflite").writeText("x")
        File(dir, "tracer.tflite").writeText("x")
        assertEquals(emptySet<String>(), TranslatePack.installed(dir))
        File(dir, "reader-ko.tflite").writeText("x")
        assertEquals(emptySet<String>(), TranslatePack.installed(dir))
        File(dir, "ko.dict.txt").writeText("x")
        assertEquals(setOf("ko"), TranslatePack.installed(dir))
        dir.deleteRecursively()
    }

    @Test
    fun files_needed_for_a_language() {
        assertEquals(
            listOf("sorter.tflite", "tracer.tflite", "reader-ja.tflite", "ja.dict.txt"),
            TranslatePack.filesFor(setOf("ja")).map { it.name },
        )
        assertEquals(8, TranslatePack.filesFor(setOf("zh", "ko", "ja", "xx")).size)
    }

    @Test
    fun latin_letters_share_the_chinese_reader() {
        assertEquals(
            listOf("sorter.tflite", "tracer.tflite", "reader-zh.tflite", "zh.dict.txt"),
            TranslatePack.filesFor(setOf("latin")).map { it.name },
        )
        assertEquals("each file once", 4, TranslatePack.filesFor(setOf("zh", "latin")).size)
        val dir = tmp()
        for (f in listOf("sorter.tflite", "tracer.tflite", "reader-zh.tflite", "zh.dict.txt")) File(dir, f).writeText("x")
        assertEquals(setOf("zh", "latin"), TranslatePack.installed(dir))
        dir.deleteRecursively()
    }

    private fun files(n: Int) = (1..n).map { TranslatePack.PackFile("f$it", 10, "x") }

    @Test
    fun files_download_at_the_same_time() {
        // Each fetch waits until all four have started: one after another, this never finishes.
        val started = CountDownLatch(4)
        val (ok, msg) = TranslatePack.fetchAll(files(4), parallel = 4, status = {}) { _, _ ->
            started.countDown()
            if (started.await(5, TimeUnit.SECONDS)) null else "the others never started"
        }
        assertTrue(msg, ok)
    }

    @Test
    fun a_failed_file_fails_the_pack_and_says_which() {
        val (ok, msg) = TranslatePack.fetchAll(files(3), parallel = 3, status = {}) { f, _ ->
            if (f.name == "f2") "f2 answered 404" else null
        }
        assertFalse(ok)
        assertEquals("Translation pack download failed: f2 answered 404", msg)
    }

    @Test
    fun progress_counts_megabytes_across_files() {
        val seen = mutableListOf<String>()
        val big = (1..2).map { TranslatePack.PackFile("f$it", 3_000_000, "x") }
        TranslatePack.fetchAll(big, parallel = 2, status = { synchronized(seen) { seen.add(it) } }) { f, got ->
            got(f.size)
            null
        }
        assertEquals("Downloading the translation pack: 6 of 6 MB", seen.last())
    }

    @Test
    fun a_download_that_would_pass_the_pinned_size_stops_at_once_and_keeps_nothing() {
        val dir = tmp()
        val size = 100_000
        val f = TranslatePack.PackFile("x.bin", size.toLong(), sha(ByteArray(size)))
        var served = 0L
        // An endless stream: the install must not read on past the size it was promised.
        val endless = object : java.io.InputStream() {
            override fun read(): Int { served++; return 0 }
            override fun read(b: ByteArray, off: Int, len: Int): Int { java.util.Arrays.fill(b, off, off + len, 0); served += len; return len }
        }
        File(dir, "x.bin").writeText("older copy")
        assertFalse(TranslatePack.install(dir, f, endless))
        assertTrue("read $served bytes of a $size byte file", served <= size + 128 * 1024)
        assertFalse(File(dir, "x.bin").exists())
        assertFalse(File(dir, "x.bin.part").exists())
        dir.deleteRecursively()
    }
}
