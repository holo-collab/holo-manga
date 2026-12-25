package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class DeepLinkTest {
    @Before fun fresh() = DeepLink.resetForTest()

    @Test fun recognizes_allowed_deep_links() {
        assertTrue(DeepLink.isDeepLink("holomanga://add-repo?url=https%3A%2F%2Fexample.com%2Findex.json"))
        assertTrue(DeepLink.isDeepLink("HOLOMANGA://ADD-EXTENSION/?pkg=demo.src"))
        assertFalse(DeepLink.isDeepLink("holomanga://anilist-auth#access_token=x"))
        assertFalse(DeepLink.isDeepLink("https://example.com/add-repo?url=x"))
        assertFalse(DeepLink.isDeepLink("content://backup/file.tachibk"))
        assertFalse(DeepLink.isDeepLink(""))

        val hasMihon = "tachiyomi" in DeepLinkSchemes.ALLOWED
        assertEquals(hasMihon, DeepLink.isDeepLink("tachiyomi://add-repo?url=https://example.com/index.json"))
        assertEquals(hasMihon, DeepLink.isDeepLink("aniyomi://add-extension?pkg=demo.anime"))
    }

    @Test fun buffers_cold_launch_link_and_delivers_once() {
        val got = mutableListOf<String>()
        val first = "holomanga://add-repo?url=https://a.example/index.json"
        val second = "holomanga://add-extension?pkg=demo.src"
        DeepLink.receive(first)
        DeepLink.receive(second)
        assertTrue(got.isEmpty())
        DeepLink.engineReady { got += it }
        assertEquals(listOf(second), got)
        DeepLink.engineReady { got += it }
        assertEquals(listOf(second), got)
    }

    @Test fun delivers_warm_links_immediately() {
        val got = mutableListOf<String>()
        DeepLink.engineReady { got += it }
        DeepLink.receive("holomanga://anilist-auth?code=ignore")
        DeepLink.receive("holomanga://add-repo?url=https://b.example/index.json")
        assertEquals(listOf("holomanga://add-repo?url=https://b.example/index.json"), got)
    }
}
