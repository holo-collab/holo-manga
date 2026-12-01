package dev.mangareader.app

import javax.crypto.Cipher
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * AnimePahe encrypts each piece with the number in its file name as the IV, not its
 * position in the playlist, and leaves "segment-2" out of the list.
 */
class PieceIvTest {
    private val key = ByteArray(16) { (it * 7 + 3).toByte() }

    // The first packet of a real AnimePahe piece: a PAT pointing at PMT 0x0FFF.
    private val patHead = intArrayOf(0x47, 0x40, 0x00, 0x10, 0x00, 0x00, 0xB0, 0x0D, 0x00, 0x01, 0xC1, 0x00, 0x00, 0x00, 0x01, 0xEF, 0xFF, 0x36, 0x90, 0xE2, 0x3D)

    private fun piece(): ByteArray {
        val p = ByteArray(188 * 3) { 0xFF.toByte() }
        patHead.forEachIndexed { i, b -> p[i] = b.toByte() }
        p[188] = 0x47; p[188 * 2] = 0x47
        return p
    }

    private fun encrypt(plain: ByteArray, iv: Long): ByteArray {
        val ivb = ByteArray(16).also { for (i in 0 until 8) it[15 - i] = (iv shr (8 * i)).toByte() }
        val c = Cipher.getInstance("AES/CBC/PKCS5Padding")
        c.init(Cipher.ENCRYPT_MODE, SecretKeySpec(key, "AES"), IvParameterSpec(ivb))
        return c.doFinal(plain)
    }

    @Test
    fun real_pat_passes_the_checksum_and_a_damaged_one_fails() {
        val p = piece()
        assertTrue(StreamProxy.validPat(p))
        p[15] = 0xE8.toByte() // what the wrong IV did to PMT PID byte
        assertFalse(StreamProxy.validPat(p))
    }

    @Test
    fun number_in_file_name_wins_when_playlist_position_is_wrong() {
        val data = encrypt(piece(), 4)
        val iv = StreamProxy.pickIv(data, key, "3", "https://v/x/segment-4-v1-a1.jpg")
        assertEquals("4", iv)
        assertArrayEquals(piece(), StreamProxy.decryptAes128(data, key, iv))
    }

    @Test
    fun playlist_position_is_kept_when_it_is_right() {
        val data = encrypt(piece(), 2)
        assertEquals("2", StreamProxy.pickIv(data, key, "2", "https://v/x/segment-9.ts"))
    }

    @Test
    fun nothing_checks_out_keeps_the_playlist_iv() {
        val data = encrypt(ByteArray(188 * 3) { 1 }, 5)
        assertEquals("3", StreamProxy.pickIv(data, key, "3", "https://v/x/segment-4.ts"))
    }
}
