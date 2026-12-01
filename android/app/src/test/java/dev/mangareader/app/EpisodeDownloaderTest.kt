package dev.mangareader.app

import dev.mangareader.app.EpisodeDownloader.Candidate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class EpisodeDownloaderTest {
    private fun c(title: String, url: String = "", preferred: Boolean = false) = Candidate(title, url, preferred)

    @Test
    fun orderPutsQualityFirstThenPlainFiles() {
        val vids = listOf(
            c("1080p (HLS)", "https://v/1080.m3u8"),
            c("720p (HLS)", "https://v/720.m3u8"),
            c("720p"),
            c("360p"),
        )
        assertEquals(listOf(2, 1, 3, 0), EpisodeDownloader.downloadOrder(vids, "720p"))
        assertEquals("no setting: plain files first, extension order kept", listOf(2, 3, 0, 1), EpisodeDownloader.downloadOrder(vids, ""))
        assertEquals("no match: same as no setting", listOf(2, 3, 0, 1), EpisodeDownloader.downloadOrder(vids, "480p"))
    }

    @Test
    fun preferredBreaksTiesWithinTheSameKind() {
        val vids = listOf(c("720p a"), c("720p b", preferred = true))
        assertEquals(listOf(1, 0), EpisodeDownloader.downloadOrder(vids, "720p"))
    }

    @Test
    fun masterPlaylistPicksHighestBandwidth() {
        val master = """
            #EXTM3U
            #EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360
            low/index.m3u8
            #EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720
            hi/index.m3u8
        """.trimIndent()
        assertEquals("https://h/x/hi/index.m3u8", EpisodeDownloader.hlsVariant(master, "https://h/x/master.m3u8"))
        assertNull(EpisodeDownloader.hlsVariant("#EXTM3U\n#EXTINF:4,\na.ts\n", "https://h/x/p.m3u8"))
    }

    @Test
    fun mediaPlaylistListsPiecesWithKeysAndIvs() {
        val pl = """
            #EXTM3U
            #EXT-X-MEDIA-SEQUENCE:5
            #EXT-X-KEY:METHOD=AES-128,URI="key.bin"
            #EXTINF:4,
            segment-5.ts
            #EXTINF:4,
            https://cdn/segment-6.ts
            #EXT-X-KEY:METHOD=NONE
            #EXTINF:4,
            segment-7.ts
            #EXT-X-ENDLIST
        """.trimIndent()
        val m = EpisodeDownloader.hlsPieces(pl, "https://h/v/index.m3u8")
        assertNull(m.map)
        assertEquals(listOf("https://h/v/segment-5.ts", "https://cdn/segment-6.ts", "https://h/v/segment-7.ts"), m.pieces.map { it.url })
        assertEquals(StreamProxy.Key("https://h/v/key.bin", "5"), m.pieces[0].key)
        assertEquals(StreamProxy.Key("https://h/v/key.bin", "6"), m.pieces[1].key)
        assertNull(m.pieces[2].key)
    }

    @Test
    fun initPieceIsKept() {
        val pl = "#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4,\nseg1.m4s\n"
        val m = EpisodeDownloader.hlsPieces(pl, "https://h/v/index.m3u8")
        assertEquals("https://h/v/init.mp4", m.map)
        assertEquals(1, m.pieces.size)
    }

    @Test
    fun subtitleExtensionFromAddressOrText() {
        assertEquals("vtt", EpisodeDownloader.subtitleExt("https://s/en.vtt?x=1", ""))
        assertEquals("ass", EpisodeDownloader.subtitleExt("https://s/sub", "[Script Info]\nTitle: x"))
        assertEquals("vtt", EpisodeDownloader.subtitleExt("https://s/sub", "WEBVTT\n\n"))
        assertEquals("srt", EpisodeDownloader.subtitleExt("https://s/sub", "1\n00:00:01,000 --> 00:00:02,000\nHi"))
    }
}
