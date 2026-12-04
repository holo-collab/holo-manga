package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.Calendar

class AutoBackupTest {
    @Test
    fun namedLikeTheEngineNamesThem() {
        val c = Calendar.getInstance().apply { set(2026, Calendar.DECEMBER, 4, 9, 5) }
        assertEquals("holo_manga_auto_2026-12-04_09-05.tachibk", AutoBackup.fileName(c.time))
    }

    @Test
    fun onlyTheOldestAutomaticBackupsBeyondTheLimitGo() {
        val names = listOf(
            "holo_manga_auto_2026-12-04_09-00.tachibk",
            "holo_manga_2026-01-01_00-00.tachibk",
            "holo_manga_auto_2026-12-02_09-00.tachibk",
            "notes.txt",
            "holo_manga_auto_2026-12-03_09-00.tachibk",
        )
        assertEquals(listOf("holo_manga_auto_2026-12-02_09-00.tachibk"), AutoBackup.toDelete(names, 2))
        assertEquals(emptyList<String>(), AutoBackup.toDelete(names, 5))
    }

    @Test
    fun offOrNoFolderMeansNoJob() {
        assertEquals(null, AutoBackup.periodMs(0, "content://f"))
        assertEquals(null, AutoBackup.periodMs(24, ""))
        assertEquals(3_600_000L, AutoBackup.periodMs(1, "content://f"))
    }
}
