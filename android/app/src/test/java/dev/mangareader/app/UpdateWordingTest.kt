package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Test

class UpdateWordingTest {
    @Test
    fun animeSummarySaysEpisodes() {
        assertEquals("No new episodes", LibraryUpdateNotifier.summaryTitle(0, 0, true))
        assertEquals("1 new episode", LibraryUpdateNotifier.summaryTitle(1, 1, true))
        assertEquals("3 new episodes in 2 anime", LibraryUpdateNotifier.summaryTitle(3, 2, true))
        assertEquals("Checking for new episodes (1 of 4)", LibraryUpdateNotifier.progressTitle(1, 4, true))
        assertEquals("2 anime couldn't be checked · see why in Updates", LibraryUpdateNotifier.failedLine(2, true))
    }

    @Test
    fun mangaSummaryUnchanged() {
        assertEquals("5 new chapters in 3 manga", LibraryUpdateNotifier.summaryTitle(5, 3, false))
        assertEquals("1 new chapter", LibraryUpdateNotifier.summaryTitle(1, 1, false))
        assertEquals("Checking for new chapters (0 of 2)", LibraryUpdateNotifier.progressTitle(0, 2, false))
        assertEquals("1 manga couldn't be checked · see why in Updates", LibraryUpdateNotifier.failedLine(1, false))
    }

    @Test
    fun mangaAndAnimeSummariesSitSideBySide() {
        // An automatic check does both sides; the anime summary must not replace the manga one.
        org.junit.Assert.assertNotEquals(LibraryUpdateNotifier.doneId(false), LibraryUpdateNotifier.doneId(true))
    }
}
