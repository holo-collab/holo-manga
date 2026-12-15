package dev.mangareader.app

import java.nio.ByteBuffer

/** AVIF pages the phone's own picture reader can't open, read by the app's decoder instead. */
object AvifPages {
    /** An AVIF file starts with an `ftyp` box naming `avif` or `avis`. */
    fun looksLikeAvif(bytes: ByteArray): Boolean {
        if (bytes.size < 12) return false
        if (bytes[4] != 'f'.code.toByte() || bytes[5] != 't'.code.toByte() || bytes[6] != 'y'.code.toByte() || bytes[7] != 'p'.code.toByte()) return false
        val brand = String(bytes, 8, 4, Charsets.US_ASCII)
        return brand == "avif" || brand == "avis"
    }

    /** Width, height and RGBA pixels, or null when it isn't AVIF or can't be read. */
    fun decode(bytes: ByteArray): Triple<Int, Int, ByteArray>? {
        if (!looksLikeAvif(bytes)) return null
        val out = try { nativeDecode(bytes) } catch (_: Throwable) { null } ?: return null
        if (out.size < 8) return null
        val head = ByteBuffer.wrap(out, 0, 8)
        val w = head.int
        val h = head.int
        if (w <= 0 || h <= 0 || out.size - 8 < w.toLong() * h * 4) return null
        return Triple(w, h, out.copyOfRange(8, 8 + w * h * 4))
    }

    @JvmStatic private external fun nativeDecode(bytes: ByteArray): ByteArray?
}
