package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LocalSafSourceTest {
    @Test
    fun naturalCompareOrdersNumericPartsProperly() {
        val sorted = listOf("ch10.cbz", "ch2.cbz", "ch1.cbz", "ch20.cbz")
            .sortedWith(LocalSafSource::naturalCompare)
        assertEquals(listOf("ch1.cbz", "ch2.cbz", "ch10.cbz", "ch20.cbz"), sorted)
    }

    @Test
    fun parseChapterNumberHandlesCommonNames() {
        assertEquals(12.5f, LocalSafSource.parseChapterNumber("Chapter 12.5 - Bonus", 1f), 0.001f)
        assertEquals(4f, LocalSafSource.parseChapterNumber("Vol.1 Ch. 04", 1f), 0.001f)
        assertEquals(7f, LocalSafSource.parseChapterNumber("007", 1f), 0.001f)
        assertEquals(3f, LocalSafSource.parseChapterNumber("Prologue", 3f), 0.001f)
    }

    @Test
    fun detectsImagesAndArchives() {
        assertTrue(LocalSafSource.isImageName("001.WEBP"))
        assertTrue(LocalSafSource.isImageName("page.avif"))
        assertFalse(LocalSafSource.isImageName("details.json"))
        assertTrue(LocalSafSource.isArchiveName("Vol 1.CBZ"))
        assertTrue(LocalSafSource.isArchiveName("ch1.zip"))
        assertFalse(LocalSafSource.isArchiveName("cover.jpg"))
    }
}
