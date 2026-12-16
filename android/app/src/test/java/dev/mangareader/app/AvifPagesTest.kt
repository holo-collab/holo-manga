package dev.mangareader.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AvifPagesTest {
    private fun box(brand: String) = byteArrayOf(0, 0, 0, 0x1c) + "ftyp".toByteArray() + brand.toByteArray() + ByteArray(16)

    @Test
    fun anAvifFileIsKnownByItsFirstBox() {
        assertTrue(AvifPages.looksLikeAvif(box("avif")))
        assertTrue(AvifPages.looksLikeAvif(box("avis")))
        assertFalse(AvifPages.looksLikeAvif(box("heic")))
        assertFalse(AvifPages.looksLikeAvif(byteArrayOf(0xff.toByte(), 0xd8.toByte(), 0xff.toByte(), 0xe0.toByte(), 0, 0, 0, 0, 0, 0, 0, 0)))
        assertFalse(AvifPages.looksLikeAvif(ByteArray(4)))
    }

    @Test
    fun otherPicturesNeverReachTheAppDecoder() {
        // A JPEG must come back null without touching the native library (absent in unit tests).
        assertNull(AvifPages.decode(byteArrayOf(0xff.toByte(), 0xd8.toByte(), 0xff.toByte(), 0xe0.toByte(), 0, 0, 0, 0, 0, 0, 0, 0)))
    }
}
