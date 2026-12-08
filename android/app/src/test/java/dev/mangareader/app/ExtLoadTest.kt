package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Test

class ExtLoadTest {
    @Test
    fun aFileThatGaveNoSourcesIsNotInstalled() {
        val files = mapOf("a" to 5L, "b" to 7L)
        assertEquals(mapOf("a" to 5L), ExtLoad.loadedVersions(files, mapOf("a" to 3)))
        assertEquals(emptyMap<String, Long>(), ExtLoad.loadedVersions(files, mapOf("b" to 0)))
    }

    @Test
    fun theReasonIsTheLoadErrorOrAPlainLine() {
        assertEquals("the extension did not load: NoClassDefFoundError: x", ExtLoad.notLoadedWhy("NoClassDefFoundError: x"))
        assertEquals("the extension did not load: it gave no sites", ExtLoad.notLoadedWhy(null))
        assertEquals("the extension did not load: it gave no sites", ExtLoad.notLoadedWhy(" "))
    }
}
