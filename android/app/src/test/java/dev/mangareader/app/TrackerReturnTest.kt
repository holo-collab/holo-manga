package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class TrackerReturnTest {
    @Before fun fresh() = TrackerReturn.resetForTest()

    @Test fun a_return_address_is_recognised() {
        assertTrue(TrackerReturn.isReturn("holomanga://anilist-auth#access_token=x&state=s"))
        assertTrue(TrackerReturn.isReturn("holomanga://myanimelist-auth?code=c&state=s"))
        assertFalse(TrackerReturn.isReturn("content://backup/file.tachibk"))
        assertFalse(TrackerReturn.isReturn("holomanga://other"))
        assertFalse(TrackerReturn.isReturn("holomanga://anilist-auth.evil.example/x"))
        assertFalse(TrackerReturn.isReturn("https://anilist-auth/"))
        assertFalse(TrackerReturn.isReturn(""))
    }

    @Test fun shikimoriAndBangumiReturnsAreTaken() {
        assertTrue(TrackerReturn.isReturn("holomanga://shikimori-auth?code=c&state=s"))
        assertTrue(TrackerReturn.isReturn("holomanga://bangumi-auth?code=c&state=s"))
        assertFalse(TrackerReturn.isReturn("holomanga://other-auth"))
        assertFalse(TrackerReturn.isReturn("holomanga://bangumi-auth.evil.example/x"))
        val got = mutableListOf<String>()
        TrackerReturn.engineReady { got += it }
        TrackerReturn.receive("holomanga://shikimori-auth?code=c&state=s")
        TrackerReturn.receive("holomanga://bangumi-auth?code=d&state=t")
        TrackerReturn.receive("holomanga://other-auth")
        assertEquals(listOf("holomanga://shikimori-auth?code=c&state=s", "holomanga://bangumi-auth?code=d&state=t"), got)
        assertEquals("holomanga://bangumi-auth", TrackerReturn.forLog("holomanga://bangumi-auth?code=d&state=t"))
    }

    @Test fun a_return_before_the_engine_is_ready_is_kept_and_delivered_once() {
        val a = "holomanga://anilist-auth#access_token=x&state=s"
        TrackerReturn.receive(a)
        val got = mutableListOf<String>()
        TrackerReturn.engineReady { got += it }
        assertEquals(listOf(a), got)
        TrackerReturn.engineReady { got += it }
        assertEquals(listOf(a), got)
    }

    @Test fun only_the_newest_return_waits_for_the_engine() {
        TrackerReturn.receive("holomanga://anilist-auth#access_token=old&state=s")
        TrackerReturn.receive("holomanga://myanimelist-auth?code=new&state=t")
        val got = mutableListOf<String>()
        TrackerReturn.engineReady { got += it }
        assertEquals(listOf("holomanga://myanimelist-auth?code=new&state=t"), got)
    }

    @Test fun a_return_after_the_engine_is_ready_goes_straight_through_and_other_links_never_do() {
        val got = mutableListOf<String>()
        TrackerReturn.engineReady { got += it }
        TrackerReturn.receive("content://backup/file.tachibk")
        assertEquals(emptyList<String>(), got)
        TrackerReturn.receive("holomanga://anilist-auth#access_token=x&state=s")
        assertEquals(1, got.size)
    }

    @Test fun a_return_is_logged_without_its_secrets() {
        assertEquals("holomanga://anilist-auth", TrackerReturn.forLog("holomanga://anilist-auth#access_token=x&state=s"))
        assertEquals("holomanga://myanimelist-auth", TrackerReturn.forLog("holomanga://myanimelist-auth?code=c&state=s"))
        assertEquals("(an address)", TrackerReturn.forLog("not an address"))
    }
}
