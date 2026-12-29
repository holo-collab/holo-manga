package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdateWordingTest {
    @Test fun indonesianSummaryPreservesTitlesAndFallsBackForMissingMessages() {
        val n = LibraryUpdateNotifier
        try {
            UiMessages.load("""{
                "{n} new chapters in {titles} titles":"{n} bab baru dalam {titles} judul",
                "{n} new · {title}":"{n} baru · {title}"
            }""")
            val items = listOf(LibraryUpdateNotifier.Companion.Updated("Chapter {n}", 3))
            val text = n.doneText(3, 2, 0, items, false, false)!!
            assertEquals("3 bab baru dalam 2 manga", text.title)
            assertEquals("3 baru · Chapter {n}", text.collapsed)
            assertEquals("1 new episode", n.summaryTitle(1, 1, true))
        } finally {
            UiMessages.load("{}")
        }
    }

    @Test
    fun animeSummarySaysEpisodes() {
        assertEquals("No new episodes", LibraryUpdateNotifier.summaryTitle(0, 0, true))
        assertEquals("1 new episode", LibraryUpdateNotifier.summaryTitle(1, 1, true))
        assertEquals("3 new episodes in 2 anime", LibraryUpdateNotifier.summaryTitle(3, 2, true))
        assertEquals("Checking for new episodes (1 of 4)", LibraryUpdateNotifier.progressTitle(1, 4, true))
        assertEquals("2 couldn't be checked", LibraryUpdateNotifier.failedLine(2))
    }

    @Test
    fun mangaSummaryUnchanged() {
        assertEquals("5 new chapters in 3 titles", LibraryUpdateNotifier.summaryTitle(5, 3, false))
        assertEquals("1 new chapter", LibraryUpdateNotifier.summaryTitle(1, 1, false))
        assertEquals("Checking for new chapters (0 of 2)", LibraryUpdateNotifier.progressTitle(0, 2, false))
        assertEquals("1 couldn't be checked", LibraryUpdateNotifier.failedLine(1))
    }

    @Test
    fun mangaAndAnimeSummariesSitSideBySide() {
        // An automatic check does both sides; the anime summary must not replace the manga one.
        org.junit.Assert.assertNotEquals(LibraryUpdateNotifier.doneId(false), LibraryUpdateNotifier.doneId(true))
    }
}

class UpdateNotificationTextTest {
    private val n = LibraryUpdateNotifier
    private fun u(t: String, c: Int) = LibraryUpdateNotifier.Companion.Updated(t, c)

    @Test fun oneLinePerTitleWithCounts() {
        val t = n.doneText(5, 4, 0, listOf(u("My Neighbor Ms. Kurokawa", 2), u("Ponkotsu, Fuukiiin", 1)), false, false)!!
        assertEquals("5 new chapters in 4 titles", t.title)
        assertEquals(listOf("2 new · My Neighbor Ms. Kurokawa", "1 new · Ponkotsu, Fuukiiin"), t.lines)
        assertEquals("2 new · My Neighbor Ms. Kurokawa +1 more", t.collapsed)
    }

    @Test fun theCountComesFirstSoALongTitleCutByTheSystemKeepsIt() {
        val long = "A very long title that the system will cut somewhere near the end of the line"
        val line = n.titleLine(u(long, 12))
        assertEquals("12 new · $long", line)
        assertEquals("12 new · A very", line.take(15))
        assertEquals("1 new · X", n.titleLine(u("X", 1)))
        assertEquals("X", n.titleLine(u("X", 0)))
    }

    @Test fun animeKeepsItsEpisodeWordingAndCountFirst() {
        val t = n.doneText(3, 1, 0, listOf(u("Show", 3)), true, false)!!
        assertEquals("3 new episodes", t.title)
        assertEquals(listOf("3 new · Show"), t.lines)
        assertEquals("1 new episode", n.summaryTitle(1, 1, true))
    }

    @Test fun atMostSixLinesThenMore() {
        val titles = (1..9).map { u("T$it", 1) }
        val t = n.doneText(9, 9, 0, titles, false, false)!!
        assertEquals(7, t.lines.size); assertEquals("+3 more", t.lines.last())
    }

    @Test fun failedNoteIsTheLastShortLine() {
        val t = n.doneText(1, 1, 189, listOf(u("A", 1)), false, false)!!
        assertEquals("189 couldn't be checked", t.lines.last()); assertEquals("1 new · A", t.collapsed)
        // With many titles the failure note still has its own line, inside seven in all.
        val many = n.doneText(9, 9, 3, (1..9).map { u("T$it", 1) }, false, false)!!
        assertEquals(7, many.lines.size); assertEquals("+4 more", many.lines[5]); assertEquals("3 couldn't be checked", many.lines[6])
    }

    @Test fun noConnectionSaidOnceAndNothingListedAsFailed() {
        val t = n.doneText(0, 0, 189, emptyList(), false, true)!!
        assertEquals("Couldn't check for updates", t.title)
        assertEquals(listOf("No connection"), t.lines)
    }

    @Test fun nothingToSayGivesNothing() {
        assertEquals(null, n.doneText(0, 0, 0, emptyList(), false, false))
    }

    @Test fun parsesCountAndTitleWithCommas() {
        assertEquals(listOf(u("Ponkotsu, Fuukiiin", 3)), n.parseTitles("3\tPonkotsu, Fuukiiin\n"))
    }

    @Test fun aStoppedCheckSaysSoEvenWhenItFoundNothing() {
        val none = n.doneText(0, 0, 0, emptyList(), false, false, total = 389, stopped = true, checked = 120)!!
        assertEquals("Stopped · checked 120 of 389", none.title)
        assertEquals("No new chapters", none.collapsed)
        val some = n.doneText(3, 2, 1, listOf(u("A", 2), u("B", 1)), false, false, total = 389, stopped = true, checked = 120)!!
        assertEquals("Stopped · checked 120 of 389", some.title)
        assertEquals(listOf("3 new chapters in 2 titles", "2 new · A", "1 new · B", "1 couldn't be checked"), some.lines)
        // A check that ran to the end is worded as before.
        assertEquals(null, n.doneText(0, 0, 0, emptyList(), false, false, total = 389, stopped = false, checked = 389))
    }

    @Test fun aConnectionLostPartWayIsSaidPlainly() {
        val t = n.doneText(3, 2, 0, listOf(u("A", 2), u("B", 1)), false, false, unreached = 190, total = 389)!!
        assertEquals("Checked 199 of 389 · connection lost", t.title)
        assertEquals("3 new chapters in 2 titles", t.lines.first())
        assertEquals("The rest were not checked", t.lines.last())
    }

    @Test fun aConnectionLostWithNothingNewStillHasASummary() {
        val t = n.doneText(0, 0, 0, emptyList(), false, false, unreached = 5, total = 10)!!
        assertEquals("Checked 5 of 10 · connection lost", t.title)
        assertEquals("The rest were not checked", t.collapsed)
    }

    @Test fun compactChipTextAndLiveUpdateExtraMatchAndroid16Spec() {
        assertEquals("android.requestPromotedOngoing", n.EXTRA_REQUEST_PROMOTED_ONGOING)
        assertEquals("...", n.compactChipText(0, 0))
        assertEquals("0/10", n.compactChipText(0, 10))
        assertEquals("12/80", n.compactChipText(12, 80))
        assertEquals("12%", n.compactChipText(123, 1000))
        assertEquals("100%", n.compactChipText(1000, 1000))
        assertEquals("100/100", n.compactChipText(120, 100))
    }
}
