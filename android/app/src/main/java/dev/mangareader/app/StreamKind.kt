package dev.mangareader.app

/** What a video address really hands over, read from the site's answer (its type and first bytes), never from how the address ends. */
enum class StreamKind(val isPlaylist: Boolean) {
    /** A playlist of pieces (HLS). */
    HLS(true),
    /** A DASH manifest. */
    DASH(false),
    /** One video file (or anything the player should look at itself). */
    FILE(false),
    /** A web page or a data answer: a provider's block page, an expired-link page, an error page. */
    WEB_PAGE(false),
    ;

    companion object {
        /** How many first bytes are worth reading. */
        const val HEAD_BYTES = 64

        fun of(contentType: String, head: ByteArray): StreamKind {
            val type = contentType.lowercase()
            val text = String(head, Charsets.ISO_8859_1).trimStart('﻿', ' ', '\t', '\r', '\n', 'ï', '»', '¿')
            val low = text.lowercase()
            return when {
                text.startsWith("#EXTM3U") || type.contains("mpegurl") -> HLS
                type.contains("dash+xml") || low.contains("<mpd") -> DASH
                type.contains("text/html") || low.startsWith("<!doctype html") || low.startsWith("<html") -> WEB_PAGE
                type.contains("json") -> WEB_PAGE
                else -> FILE
            }
        }
    }
}

/** The words the failure card shows. The technical name of an error goes to the log only. */
object PlayWords {
    const val WEB_PAGE = "This site sent a web page instead of a video."
    private const val GENERIC = "This video could not be played."

    fun forError(errorCodeName: String): String = when (errorCodeName.removePrefix("ERROR_CODE_")) {
        "PARSING_CONTAINER_UNSUPPORTED", "PARSING_CONTAINER_MALFORMED", "PARSING_MANIFEST_MALFORMED", "PARSING_MANIFEST_UNSUPPORTED" ->
            "This site sent something that is not a video this phone can read."
        "IO_NETWORK_CONNECTION_FAILED", "IO_NETWORK_CONNECTION_TIMEOUT" -> "The site did not answer."
        "IO_BAD_HTTP_STATUS", "IO_INVALID_HTTP_CONTENT_TYPE", "IO_CLEARTEXT_NOT_PERMITTED", "IO_NO_PERMISSION" -> "The site would not hand over this video."
        "IO_FILE_NOT_FOUND" -> "This video is no longer there."
        "DECODING_FAILED", "DECODER_INIT_FAILED", "DECODER_QUERY_FAILED", "DECODING_FORMAT_UNSUPPORTED", "DECODING_FORMAT_EXCEEDS_CAPABILITIES" ->
            "This video's format can't be played on this phone."
        else -> GENERIC
    }

    /** The AV1 helper could not start, or the file was not AV1 after all. */
    const val AV1_FAILED = "This video's format can't be played on this phone."
}

/** How long a step that asks a site for an episode's videos is waited for. */
object Patience {
    /** The waits for one step: an ordinary one gets two tries of 30 seconds (some sites need over 15 seconds for one answer, and a second try of a too-short wait fails the same way); a step with its own long wait gets that once. */
    fun waitsS(normalS: Long): List<Long> = if (normalS <= 10L) listOf(30L, 30L) else listOf(normalS)
}
