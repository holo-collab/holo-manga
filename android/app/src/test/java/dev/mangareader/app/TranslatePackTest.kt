package dev.mangareader.app

import java.io.ByteArrayInputStream
import java.io.File
import java.nio.file.Files
import java.security.MessageDigest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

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
}
