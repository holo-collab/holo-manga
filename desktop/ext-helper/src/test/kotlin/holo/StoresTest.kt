package holo

import java.io.File
import java.nio.file.Files
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class StoresTest {
    private val dir: File = Files.createTempDirectory("holo-stores").toFile()

    @Test
    fun cookies_set_in_one_run_are_there_in_the_next() {
        val file = File(dir, "cookies.json")
        CookieStore(file).set("https://animepahe.pw/api", "cf_clearance=abc; Domain=.animepahe.pw; Path=/; Max-Age=3600; Secure; HttpOnly")
        assertEquals("cf_clearance=abc", CookieStore(file).get("https://animepahe.pw/anime/x"))
    }

    @Test
    fun an_expired_cookie_is_not_loaded_again() {
        val file = File(dir, "cookies.json")
        CookieStore(file).set("https://example.org/", "gone=1; Max-Age=0")
        assertNull(CookieStore(file).get("https://example.org/"))
    }

    @Test
    fun a_cookie_with_the_same_name_replaces_the_old_one() {
        val store = CookieStore(File(dir, "cookies.json"))
        store.set("https://example.org/", "a=1; Max-Age=3600")
        store.set("https://example.org/", "a=2; Max-Age=3600")
        assertEquals("a=2", store.get("https://example.org/"))
    }

    @Test
    fun a_site_identity_is_kept_between_runs() {
        val file = File(dir, "agents.json")
        SiteAgents(file).put("animepahe.pw", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15")
        assertEquals("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15", SiteAgents(file)["animepahe.pw"])
        assertNull(SiteAgents(file)["other.site"])
    }
}
