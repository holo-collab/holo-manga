package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a video address really is is decided from the site's answer, not from how the address ends. */
class StreamKindTest {
    private fun b(s: String) = s.toByteArray()

    @Test
    fun a_playlist_is_a_playlist_whatever_the_address_ends_in() {
        assertEquals(StreamKind.HLS, StreamKind.of("application/vnd.apple.mpegurl", b("#EXTM3U\n#EXT-X-VERSION:3")))
        assertEquals(StreamKind.HLS, StreamKind.of("application/x-mpegURL; charset=utf-8", ByteArray(0)))
        assertEquals(StreamKind.HLS, StreamKind.of("text/plain", b("#EXTM3U\n#EXTINF:4,")))
        assertEquals(StreamKind.HLS, StreamKind.of("application/octet-stream", b("﻿  \n#EXTM3U")))
    }

    @Test
    fun a_dash_manifest_is_dash() {
        assertEquals(StreamKind.DASH, StreamKind.of("application/dash+xml", b("<?xml version=\"1.0\"?><MPD")))
        assertEquals(StreamKind.DASH, StreamKind.of("text/xml", b("<?xml version=\"1.0\"?>\n<MPD xmlns=")))
    }

    @Test
    fun a_web_page_is_not_a_video() {
        assertEquals(StreamKind.WEB_PAGE, StreamKind.of("text/html; charset=utf-8", b("<!DOCTYPE html><html>")))
        assertEquals(StreamKind.WEB_PAGE, StreamKind.of("", b("  <html><head>")))
        assertEquals(StreamKind.WEB_PAGE, StreamKind.of("application/octet-stream", b("<!doctype HTML>")))
        assertEquals(StreamKind.WEB_PAGE, StreamKind.of("application/json", b("{\"error\":\"expired\"}")))
    }

    @Test
    fun a_video_file_is_a_file() {
        assertEquals(StreamKind.FILE, StreamKind.of("video/mp4", byteArrayOf(0, 0, 0, 0x18, 0x66, 0x74, 0x79, 0x70)))
        assertEquals(StreamKind.FILE, StreamKind.of("application/octet-stream", byteArrayOf(0x1A, 0x45, 0xDF.toByte(), 0xA3.toByte())))
        assertEquals(StreamKind.FILE, StreamKind.of("image/jpeg", byteArrayOf(0x47, 0x40, 0x00, 0x10)))
        assertEquals(StreamKind.FILE, StreamKind.of("", ByteArray(0)))
    }

    @Test
    fun the_address_of_a_sniffed_playlist_gets_the_playlist_ending() {
        assertTrue(StreamKind.HLS.isPlaylist)
        assertFalse(StreamKind.FILE.isPlaylist)
    }
}
