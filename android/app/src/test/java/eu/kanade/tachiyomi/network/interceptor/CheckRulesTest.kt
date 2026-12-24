package eu.kanade.tachiyomi.network.interceptor

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class CheckRulesTest {
    private val V = CheckRules.Verdict.values().associateBy { it.name }

    @Test
    fun aTickBoxPageNeedsAPersonAtOnce() {
        assertEquals(V["NEEDS_PERSON"], CheckRules.verdict("Just a moment...", "example.org\nVerify you are human", 500))
    }

    @Test
    fun aCheckPageStillShowingAfterTheHiddenLimitNeedsAPerson() {
        val page = "example.org\nPerforming security verification"
        assertEquals(V["WAIT"], CheckRules.verdict("Just a moment...", page, CheckRules.HIDDEN_LIMIT_MS - 1))
        assertEquals(V["NEEDS_PERSON"], CheckRules.verdict("Just a moment...", page, CheckRules.HIDDEN_LIMIT_MS))
    }

    @Test
    fun aRefusalIsFinalAtOnce() {
        assertEquals(V["BLOCKED"], CheckRules.verdict("Attention Required! | Cloudflare", "Sorry, you have been blocked", 0))
        assertEquals(V["BLOCKED"], CheckRules.verdict("Access denied", "Error 1020", 0))
    }

    @Test
    fun aPageThatIsNotACheckWasLetIn() {
        assertEquals(V["LOADED"], CheckRules.verdict("Some Site", "Popular titles", 1_000))
    }

    @Test
    fun anEmptyPageKeepsWaiting() {
        assertEquals(V["WAIT"], CheckRules.verdict(null, null, 60_000))
        assertEquals(V["WAIT"], CheckRules.verdict("", "  ", 1_000))
    }

    @Test
    fun theScriptResultIsUnquoted() {
        // evaluateJavascript hands a string back as JSON.
        assertEquals("Verify you are human\nsecond", CheckRules.fromScript("\"Verify you are human\\nsecond\""))
        assertEquals("", CheckRules.fromScript("null"))
        assertEquals("", CheckRules.fromScript(null))
    }

    @Test
    fun aFailedCheckAnswersLaterRequestsForTheSameHostAtOnce() {
        val f = FailedChecks(ttlMs = 1_000)
        assertFalse(f.recent("a.example.org", 0))
        f.failed("a.example.org", 100)
        assertTrue(f.recent("a.example.org", 100))
        assertTrue(f.recent("a.example.org", 1_099))
        assertFalse(f.recent("b.example.org", 500))
    }

    @Test
    fun theMemoRunsOutAndCanBeCleared() {
        val f = FailedChecks(ttlMs = 1_000)
        f.failed("a.example.org", 0)
        assertFalse(f.recent("a.example.org", 1_001))
        f.failed("a.example.org", 2_000)
        f.passed("a.example.org")
        assertFalse(f.recent("a.example.org", 2_001))
    }

    @Test
    fun theErrorWordsAreTheOnesTheAppAlreadyRecognises() {
        assertTrue(CheckRules.error(403).contains("Cloudflare protection (403)"))
        assertTrue(CheckRules.error(503).contains("(503)"))
    }

    @Test
    fun powBlockPagesAreRecognizedGenericallyOnAnyHost() {
        val stockPow = "<!doctype html><html><script src=\"challenge-assets/challenge.js\"></script><h1>Browser verification</h1><p>Checking that you're not a bot...</p></html>"
        val strippedPow = "<!doctype html><html><script src=\"/a.js\"></script><h1>Browser verification</h1><p>Checking that you're not a bot...</p><pre id=c>1</pre><pre id=d>20</pre></html>"
        assertTrue(CheckRules.isChallenge(200, "AnyServer", null, "/manga", "text/html; charset=utf-8", stockPow))
        assertTrue(CheckRules.isChallenge(200, "AnyServer", null, "/feed", "text/html", strippedPow))
        assertTrue(CheckRules.isChallenge(403, "cloudflare", null, "/", "text/html", "<html>denied</html>"))
        assertFalse(CheckRules.isChallenge(200, "AnyServer", null, "/manga", "application/json", "{\"ok\":true}"))
        assertFalse(CheckRules.isChallenge(200, "AnyServer", null, "/title", "text/html", "<html><h1>Browser verification guide</h1></html>"))
        assertEquals(V["WAIT"], CheckRules.verdict("Site - Browser verification...", "Checking that you're not a bot...", 1_000))
    }

    @Test
    fun cloudflareInterceptorTracksAndClearsFailedChecksByUrl() {
        val url = "https://mangadot.test/manga/175"
        CloudflareInterceptor.clearFailedCheck(url)
        assertFalse(CloudflareInterceptor.hasFailedCheck(url))
        val f = FailedChecks(ttlMs = 60_000)
        f.failed("mangadot.test", 1_000)
        assertTrue(f.recent("mangadot.test", 30_000))
        f.passed("mangadot.test")
        assertFalse(f.recent("mangadot.test", 30_000))
    }

    @Test
    fun blockedVerdictUsesLongerCooldownThanOrdinaryFailure() {
        val f = FailedChecks(ttlMs = CheckRules.FAILED_TTL_MS)
        f.failed("blocked.test", 1_000, CheckRules.BLOCKED_TTL_MS)
        f.failed("person.test", 1_000, CheckRules.FAILED_TTL_MS)
        assertTrue(f.recent("blocked.test", 1_000 + 120_000))
        assertFalse(f.recent("person.test", 1_000 + 120_000))
        assertFalse(f.recent("blocked.test", 1_000 + CheckRules.BLOCKED_TTL_MS + 1))
    }
}
