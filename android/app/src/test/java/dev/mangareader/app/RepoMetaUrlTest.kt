package dev.mangareader.app

import org.json.JSONArray
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RepoMetaUrlTest {
    @Test
    fun repoJsonSitsBesideTheIndex() {
        val want = "https://raw.githubusercontent.com/keiyoushi/extensions/repo/repo.json"
        assertEquals(want, repoMetaUrl("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.min.json"))
        assertEquals(want, repoMetaUrl("https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.pb"))
        assertEquals(want, repoMetaUrl("https://raw.githubusercontent.com/keiyoushi/extensions/repo/"))
    }

    @Test
    fun convertedWasmAndJsReposAreIgnoredWithoutError() {
        assertTrue(isConvertedRepoJson("""{"format":"holo-wasm-extensions","version":1,"extensions":[{"name":"MangaDex","module":"m.wasm"}]}"""))
        assertTrue(isConvertedRepoJson("""{"format":"holo-js-extensions","version":1,"extensions":[{"name":"MangaDex","module":"m.js.gz","build":"jsc"}]}"""))
        assertTrue(isConvertedRepoJson("""{"extensions":[]}"""))
        assertFalse(isConvertedRepoJson("""[{"name":"Tachiyomi: MangaDex","pkg":"eu.kanade.tachiyomi.extension.all.mangadex","apk":"md.apk"}]"""))
        assertFalse(isConvertedRepoJson("<html>not found</html>"))

        val mixed = JSONArray("""[{"name":"Converted","pkg":"p.c","module":"m.js.gz"},{"name":"Tachiyomi: Legit","pkg":"eu.kanade.tachiyomi.extension.en.legit","apk":"legit.apk","code":5}]""")
        assertTrue(arrayHasConvertedModuleEntries(mixed))
        assertFalse(arrayHasConvertedModuleEntries(JSONArray("""[{"name":"Tachiyomi: Legit","pkg":"eu.kanade.tachiyomi.extension.en.legit","apk":"legit.apk","code":5}]""")))
        val out = parseRepoJsonArray(mixed, "https://example.invalid", mapOf("eu.kanade.tachiyomi.extension.en.legit" to 5L))
        assertEquals(1, out.length())
        assertEquals("Legit", out.getJSONObject(0).getString("name"))
    }
}
