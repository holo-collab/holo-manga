package dev.mangareader.app

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PlaylistAddressTest {
    @Test
    fun plain_playlist_addresses_are_playlists() {
        assertTrue(StreamProxy.isPlaylistAddress("https://cdn.example/a/index.m3u8"))
        assertTrue(StreamProxy.isPlaylistAddress("https://cdn.example/a/INDEX.M3U8?token=1"))
    }

    @Test
    fun an_extensions_own_server_with_the_playlist_inside_is_a_playlist() {
        // Extensions built on the shared m3u8 server library hand over their own local server.
        val local = "http://localhost:41233/m3u8?url=https%3A%2F%2Fcdn.example%2Fabc%2F1280x720%2Fvideo.m3u8&referer=https%3A%2F%2Fsite.example%2F"
        assertTrue(StreamProxy.isPlaylistAddress(local))
        assertTrue(StreamProxy.isPlaylistAddress("http://localhost:5000/m3u8?url=x"))
    }

    @Test
    fun video_files_and_pieces_are_not_playlists() {
        assertFalse(StreamProxy.isPlaylistAddress("https://cdn.example/ep1.mp4"))
        assertFalse(StreamProxy.isPlaylistAddress("http://localhost:41233/segment?url=https%3A%2F%2Fcdn.example%2Fabc%2Fvideo0.jpeg"))
        assertFalse(StreamProxy.isPlaylistAddress("https://kwik.example/stream/hls-m3u8-guide.mp4"))
    }
}
