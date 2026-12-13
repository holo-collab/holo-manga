package dev.mangareader.app

import android.net.Uri
import android.util.Log
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.RandomAccessFile
import java.net.HttpURLConnection
import java.net.URL
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Extracts embedded `.ttf`/`.otf`/`.ttc` font attachments from a Matroska/MKV stream via
 * byte-range requests (or local file reads) so `libass` renders stylized fansub fonts cleanly.
 */
object MkvFontExtractor {
    private const val TAG = "HoloPlayer"
    private const val HEADER_PROBE_BYTES = 65_536
    private const val MAX_ATTACHMENTS_BYTES = 64 * 1024 * 1024

    private const val ID_EBML = 0x1A45DFA3L
    private const val ID_SEGMENT = 0x18538067L
    private const val ID_SEEK_HEAD = 0x114D9B74L
    private const val ID_SEEK = 0x4DBBL
    private const val ID_SEEK_ID = 0x53ABL
    private const val ID_SEEK_POS = 0x53ACL
    private const val ID_ATTACHMENTS = 0x1941A469L
    private const val ID_ATTACHED_FILE = 0x61A7L
    private const val ID_FILE_NAME = 0x466EL
    private const val ID_FILE_MIME = 0x4660L
    private const val ID_FILE_DATA = 0x465CL

    private data class EbmlElem(val id: Long, val size: Long, val dataStart: Int, val nextPos: Int)
    private data class EbmlLongElem(val id: Long, val size: Long, val dataStart: Long)

    fun extractAsync(url: String, cancelled: AtomicBoolean, onFont: (String, ByteArray) -> Unit): Thread =
        Thread({
            try {
                extract(url, cancelled, onFont)
            } catch (t: Throwable) {
                Log.d(TAG, "MKV font probe skipped: ${t.javaClass.simpleName}")
            }
        }, "mkv-font-extract").apply {
            isDaemon = true
            start()
        }

    fun extract(url: String, cancelled: AtomicBoolean, onFont: (String, ByteArray) -> Unit) {
        if (cancelled.get()) return
        val reader: (Long, Int) -> ByteArray? = when {
            url.startsWith("http://") || url.startsWith("https://") -> { off, len -> readHttpRange(url, off, len, cancelled) }
            url.startsWith("file://") -> {
                val path = Uri.parse(url).path ?: return
                val f = File(path)
                if (!f.isFile) return
                { off, len -> readFileRange(f, off, len) }
            }
            url.startsWith("/") -> {
                val f = File(url)
                if (!f.isFile) return
                { off, len -> readFileRange(f, off, len) }
            }
            else -> return
        }

        val head = reader(0L, HEADER_PROBE_BYTES) ?: return
        if (cancelled.get() || head.size < 16) return
        val attOffset = findAttachmentsOffset(head) ?: return
        if (cancelled.get()) return

        // If the whole Attachments block already fell inside the first 64 KB probe, parse directly.
        if (attOffset < head.size - 12) {
            val elem = readElem(head, attOffset.toInt())
            if (elem != null && elem.id == ID_ATTACHMENTS && elem.size in 1..MAX_ATTACHMENTS_BYTES) {
                if (elem.dataStart + elem.size <= head.size) {
                    val count = emitAttachments(head.copyOfRange(elem.dataStart, elem.dataStart + elem.size.toInt()), onFont)
                    if (count > 0) Log.i(TAG, "extracted $count MKV fonts")
                    return
                }
            }
        }

        val attHead = reader(attOffset, 16) ?: return
        if (cancelled.get()) return
        val elem = readElemLong(attHead, 0) ?: return
        if (elem.id != ID_ATTACHMENTS || elem.size <= 0L || elem.size > MAX_ATTACHMENTS_BYTES) return

        val attBytes = reader(attOffset + elem.dataStart, elem.size.toInt()) ?: return
        if (cancelled.get() || attBytes.size < elem.size.toInt()) return
        val count = emitAttachments(attBytes, onFont)
        if (count > 0) Log.i(TAG, "extracted $count MKV fonts")
    }

    /** Returns the absolute byte offset of the `Attachments` (`0x1941A469`) element inside an MKV, if found in [headerBytes]. */
    fun findAttachmentsOffset(headerBytes: ByteArray): Long? {
        if (headerBytes.size < 12) return null
        val ebml = readElem(headerBytes, 0) ?: return null
        if (ebml.id != ID_EBML) return null
        val seg = readElem(headerBytes, ebml.nextPos) ?: return null
        if (seg.id != ID_SEGMENT) return null

        val segDataOffset = seg.dataStart.toLong()
        var pos = seg.dataStart
        while (pos < headerBytes.size - 4) {
            val child = readElem(headerBytes, pos) ?: break
            when (child.id) {
                ID_ATTACHMENTS -> return pos.toLong()
                ID_SEEK_HEAD -> {
                    val end = child.nextPos.coerceAtMost(headerBytes.size)
                    parseSeekHead(headerBytes, child.dataStart, end)?.let { relPos ->
                        return segDataOffset + relPos
                    }
                }
            }
            if (child.nextPos <= pos) break
            pos = child.nextPos
        }
        return null
    }

    /** Parses the payload bytes of an `Attachments` (`0x1941A469`) element and invokes [onFont] for each font file. */
    fun parseAttachments(bytes: ByteArray, onFont: (String, ByteArray) -> Unit) {
        emitAttachments(bytes, onFont)
    }

    private fun emitAttachments(bytes: ByteArray, onFont: (String, ByteArray) -> Unit): Int {
        var count = 0
        var pos = 0
        while (pos < bytes.size - 4) {
            val child = readElem(bytes, pos) ?: break
            if (child.id == ID_ATTACHED_FILE && child.size > 0) {
                val end = child.nextPos.coerceAtMost(bytes.size)
                var name = ""
                var mime = ""
                var data: ByteArray? = null
                var p = child.dataStart
                while (p < end - 2) {
                    val sub = readElem(bytes, p) ?: break
                    val subEnd = sub.nextPos.coerceAtMost(end)
                    if (sub.dataStart <= subEnd) {
                        when (sub.id) {
                            ID_FILE_NAME -> name = String(bytes, sub.dataStart, subEnd - sub.dataStart, Charsets.UTF_8).trimEnd('\u0000')
                            ID_FILE_MIME -> mime = String(bytes, sub.dataStart, subEnd - sub.dataStart, Charsets.UTF_8).trimEnd('\u0000')
                            ID_FILE_DATA -> data = bytes.copyOfRange(sub.dataStart, subEnd)
                        }
                    }
                    if (sub.nextPos <= p) break
                    p = sub.nextPos
                }
                if (data != null && isFontAttachment(name, mime)) {
                    onFont(name.ifEmpty { "font_$count.ttf" }, data)
                    count++
                }
            }
            if (child.nextPos <= pos) break
            pos = child.nextPos
        }
        return count
    }

    private fun isFontAttachment(name: String, mime: String): Boolean {
        val lowName = name.lowercase(java.util.Locale.US)
        val lowMime = mime.lowercase(java.util.Locale.US)
        return lowName.endsWith(".ttf") || lowName.endsWith(".otf") || lowName.endsWith(".ttc") ||
            "font" in lowMime || "truetype" in lowMime || "opentype" in lowMime
    }

    private fun parseSeekHead(buf: ByteArray, start: Int, end: Int): Long? {
        var pos = start
        while (pos < end - 2) {
            val seek = readElem(buf, pos) ?: break
            if (seek.id == ID_SEEK) {
                val sEnd = seek.nextPos.coerceAtMost(end)
                var idVal: Long? = null
                var posVal: Long? = null
                var p = seek.dataStart
                while (p < sEnd - 2) {
                    val sub = readElem(buf, p) ?: break
                    val subEnd = sub.nextPos.coerceAtMost(sEnd)
                    if (sub.dataStart < subEnd) {
                        when (sub.id) {
                            ID_SEEK_ID -> idVal = readUInt(buf, sub.dataStart, subEnd - sub.dataStart)
                            ID_SEEK_POS -> posVal = readUInt(buf, sub.dataStart, subEnd - sub.dataStart)
                        }
                    }
                    if (sub.nextPos <= p) break
                    p = sub.nextPos
                }
                if (idVal == ID_ATTACHMENTS && posVal != null) return posVal
            }
            if (seek.nextPos <= pos) break
            pos = seek.nextPos
        }
        return null
    }

    private fun readUInt(buf: ByteArray, start: Int, len: Int): Long {
        var v = 0L
        for (i in 0 until len.coerceAtMost(8)) {
            v = (v shl 8) or (buf[start + i].toLong() and 0xFFL)
        }
        return v
    }

    private fun readElem(buf: ByteArray, pos: Int): EbmlElem? {
        val e = readElemLong(buf, pos) ?: return null
        val ds = (pos.toLong() + e.dataStart).toInt()
        val next = if (e.size == Long.MAX_VALUE) buf.size else (pos.toLong() + e.dataStart + e.size).coerceAtMost(Int.MAX_VALUE.toLong()).toInt()
        return EbmlElem(e.id, e.size, ds, next)
    }

    private fun readElemLong(buf: ByteArray, pos: Int): EbmlLongElem? {
        if (pos >= buf.size) return null
        val (id, idLen) = readVint(buf, pos, keepMarker = true) ?: return null
        val (size, sizeLen) = readVint(buf, pos + idLen, keepMarker = false) ?: return null
        val allOnes = (1L shl (7 * sizeLen)) - 1L
        val decodedSize = if (size == allOnes) Long.MAX_VALUE else size
        return EbmlLongElem(id, decodedSize, (idLen + sizeLen).toLong())
    }

    private fun readVint(buf: ByteArray, pos: Int, keepMarker: Boolean): Pair<Long, Int>? {
        if (pos >= buf.size) return null
        val first = buf[pos].toInt() and 0xFF
        if (first == 0) return null
        var len = 1
        var mask = 0x80
        while (len <= 8 && (first and mask) == 0) {
            mask = mask ushr 1
            len++
        }
        if (len > 8 || pos + len > buf.size) return null
        var v = (if (keepMarker) first else (first and (mask - 1))).toLong()
        for (i in 1 until len) {
            v = (v shl 8) or (buf[pos + i].toLong() and 0xFFL)
        }
        return v to len
    }

    private fun readFileRange(file: File, offset: Long, length: Int): ByteArray? {
        RandomAccessFile(file, "r").use { raf ->
            if (offset >= raf.length()) return null
            raf.seek(offset)
            val want = minOf(length.toLong(), raf.length() - offset).toInt()
            val out = ByteArray(want)
            var got = 0
            while (got < want) {
                val n = raf.read(out, got, want - got)
                if (n <= 0) break
                got += n
            }
            return if (got == out.size) out else out.copyOf(got)
        }
    }

    private fun readHttpRange(url: String, offset: Long, length: Int, cancelled: AtomicBoolean): ByteArray? {
        val conn = (URL(url).openConnection() as HttpURLConnection).apply {
            connectTimeout = 8_000
            readTimeout = 20_000
            setRequestProperty("Range", "bytes=$offset-${offset + length - 1}")
            instanceFollowRedirects = true
        }
        return try {
            val code = conn.responseCode
            if (code != HttpURLConnection.HTTP_PARTIAL && code != HttpURLConnection.HTTP_OK) return null
            conn.inputStream.use { input ->
                val out = ByteArrayOutputStream(length.coerceAtMost(1024 * 1024))
                val buf = ByteArray(16_384)
                var remaining = length
                while (remaining > 0 && !cancelled.get()) {
                    val n = input.read(buf, 0, minOf(buf.size, remaining))
                    if (n <= 0) break
                    out.write(buf, 0, n)
                    remaining -= n
                }
                out.toByteArray()
            }
        } finally {
            conn.disconnect()
        }
    }
}
