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
}
