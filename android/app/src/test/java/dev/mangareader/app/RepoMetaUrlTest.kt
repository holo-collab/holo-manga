package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Test

class RepoMetaUrlTest {
    @Test
    fun repoJsonSitsBesideTheIndex() {
        val want = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/repo.json"
        assertEquals(want, repoMetaUrl("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json"))
        assertEquals(want, repoMetaUrl("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.pb"))
        assertEquals(want, repoMetaUrl("https://raw.githubusercontent.com/keiyoushi/extensions/repo/"))
    }
}
