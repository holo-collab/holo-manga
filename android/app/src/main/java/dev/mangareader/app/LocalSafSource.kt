package dev.mangareader.app

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.util.zip.ZipInputStream

/**
 * Android 11+ Scoped Storage (SAF) reader for Local Source when the user picks
 * a folder via `ACTION_OPEN_DOCUMENT_TREE` (`content://...` tree URI).
 *
 * Mirrors `crates/core/src/local.rs`:
 * - Top-level subfolders = manga titles (supports `details.json`, `cover.*`, or
 *   first image of the first chapter as fallback cover).
 * - Inside each title folder: `.cbz`/`.zip` archives or image subfolders = chapters.
 * - Image URIs are `content://...` (folder image) or `safcbz://<doc_uri>#<entry>` (archive image).
 */
object LocalSafSource {
    private const val DIR_MIME = DocumentsContract.Document.MIME_TYPE_DIR

    private data class Child(
        val docId: String,
        val uri: Uri,
        val name: String,
        val isDir: Boolean,
        val lastModified: Long,
    )

    internal fun isImageName(name: String): Boolean {
        val low = name.lowercase()
        return low.endsWith(".jpg") ||
            low.endsWith(".jpeg") ||
            low.endsWith(".png") ||
            low.endsWith(".webp") ||
            low.endsWith(".avif") ||
            low.endsWith(".gif") ||
            low.endsWith(".bmp")
    }

    internal fun isArchiveName(name: String): Boolean {
        val low = name.lowercase()
        return low.endsWith(".cbz") || low.endsWith(".zip")
    }

    internal fun naturalCompare(a: String, b: String): Int {
        var i = 0
        var j = 0
        while (i < a.length && j < b.length) {
            val ca = a[i]
            val cb = b[j]
            if (ca.isDigit() && cb.isDigit()) {
                var na = 0L
                while (i < a.length && a[i].isDigit()) {
                    na = na * 10 + (a[i] - '0')
                    i++
                }
                var nb = 0L
                while (j < b.length && b[j].isDigit()) {
                    nb = nb * 10 + (b[j] - '0')
                    j++
                }
                if (na != nb) return na.compareTo(nb)
            } else {
                val la = ca.lowercaseChar()
                val lb = cb.lowercaseChar()
                if (la != lb) return la.compareTo(lb)
                i++
                j++
            }
        }
        return a.length.compareTo(b.length)
    }

    private fun stripExt(name: String): String {
        val dot = name.lastIndexOf('.')
        return if (dot > 0) name.substring(0, dot) else name
    }

    internal fun parseChapterNumber(name: String, fallback: Float): Float {
        val low = name.lowercase()
        for (marker in listOf("chapter", "chap", "ch.", "ch", "episode", "ep.", "ep", "#")) {
            val idx = low.indexOf(marker)
            if (idx >= 0) {
                val rest = low.substring(idx + marker.length)
                val n = firstNumber(rest)
                if (n != null) return n
            }
        }
        return lastNumber(low) ?: fallback
    }

    private fun firstNumber(s: String): Float? {
        var i = 0
        while (i < s.length && !s[i].isDigit()) {
            if (s[i].isLetter()) return null
            i++
        }
        if (i >= s.length) return null
        val start = i
        while (i < s.length && s[i].isDigit()) i++
        if (i + 1 < s.length && s[i] == '.' && s[i + 1].isDigit()) {
            i++
            while (i < s.length && s[i].isDigit()) i++
        }
        return s.substring(start, i).toFloatOrNull()
    }

    private fun lastNumber(s: String): Float? {
        var i = 0
        var last: Float? = null
        while (i < s.length) {
            if (s[i].isDigit()) {
                val start = i
                while (i < s.length && s[i].isDigit()) i++
                if (i + 1 < s.length && s[i] == '.' && s[i + 1].isDigit()) {
                    i++
                    while (i < s.length && s[i].isDigit()) i++
                }
                s.substring(start, i).toFloatOrNull()?.let { last = it }
            } else {
                i++
            }
        }
        return last
    }

    private fun listChildren(ctx: Context, treeUri: Uri, parentDocId: String): List<Child> {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        val out = ArrayList<Child>()
        try {
            ctx.contentResolver.query(childrenUri, projection, null, null, null)?.use { c ->
                val iId = c.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
                val iName = c.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                val iMime = c.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)
                val iMod = c.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
                while (c.moveToNext()) {
                    val docId = if (iId >= 0) c.getString(iId) ?: continue else continue
                    val name = if (iName >= 0) c.getString(iName) ?: continue else continue
                    if (name.startsWith(".")) continue
                    val mime = if (iMime >= 0) c.getString(iMime) ?: "" else ""
                    val mod = if (iMod >= 0 && !c.isNull(iMod)) c.getLong(iMod) else 0L
                    val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
                    out.add(Child(docId, docUri, name, mime == DIR_MIME, mod))
                }
            }
        } catch (_: Throwable) {
        }
        return out
    }

    private fun readText(ctx: Context, uri: Uri): String? = try {
        ctx.contentResolver.openInputStream(uri)?.use { it.bufferedReader().readText() }
    } catch (_: Throwable) {
        null
    }

    private fun firstImageInArchive(ctx: Context, archiveUri: Uri): String? {
        val names = listArchiveImageNames(ctx, archiveUri)
        val first = names.firstOrNull() ?: return null
        return "safcbz://$archiveUri#$first"
    }

    private fun listArchiveImageNames(ctx: Context, archiveUri: Uri): List<String> {
        val names = ArrayList<String>()
        try {
            ctx.contentResolver.openInputStream(archiveUri)?.use { raw ->
                ZipInputStream(raw.buffered()).use { zis ->
                    while (true) {
                        val e = zis.nextEntry ?: break
                        if (!e.isDirectory && isImageName(e.name) && !e.name.startsWith("__MACOSX")) {
                            names.add(e.name)
                        }
                        zis.closeEntry()
                    }
                }
            }
        } catch (_: Throwable) {
        }
        names.sortWith(::naturalCompare)
        return names
    }

    private fun findCoverUri(ctx: Context, treeUri: Uri, children: List<Child>): String {
        for (c in children) {
            if (!c.isDir && c.name.lowercase().startsWith("cover.") && isImageName(c.name)) {
                return c.uri.toString()
            }
        }
        val chapters = children
            .filter { it.isDir || isArchiveName(it.name) }
            .sortedWith { a, b -> naturalCompare(stripExt(a.name), stripExt(b.name)) }
        for (ch in chapters) {
            if (ch.isDir) {
                val imgs = listChildren(ctx, treeUri, ch.docId)
                    .filter { !it.isDir && isImageName(it.name) }
                    .sortedWith { a, b -> naturalCompare(a.name, b.name) }
                if (imgs.isNotEmpty()) return imgs[0].uri.toString()
            } else {
                val first = firstImageInArchive(ctx, ch.uri)
                if (first != null) return first
            }
        }
        return ""
    }

    private fun applyDetailsJson(raw: String, obj: JSONObject) {
        val d = try {
            JSONObject(raw)
        } catch (_: Throwable) {
            return
        }
        d.optString("title").trim().takeIf { it.isNotEmpty() }?.let { obj.put("title", it) }
        d.optString("author").trim().takeIf { it.isNotEmpty() }?.let { obj.put("author", it) }
        d.optString("artist").trim().takeIf { it.isNotEmpty() }?.let { obj.put("artist", it) }
        d.optString("description").trim().takeIf { it.isNotEmpty() }?.let { obj.put("description", it) }
        val gArr = d.optJSONArray("genre")
        if (gArr != null) {
            val parts = (0 until gArr.length()).mapNotNull { i -> gArr.optString(i).trim().takeIf { it.isNotEmpty() } }
            if (parts.isNotEmpty()) obj.put("genre", parts.joinToString(", "))
        } else {
            d.optString("genre").trim().takeIf { it.isNotEmpty() }?.let { obj.put("genre", it) }
        }
        if (d.has("status")) {
            val s = d.opt("status")
            val code = when (s) {
                is Number -> s.toInt()
                is String -> when (s.trim().lowercase()) {
                    "1", "ongoing" -> 1
                    "2", "completed" -> 2
                    "3", "licensed" -> 3
                    "4", "publishing finished" -> 4
                    "5", "cancelled", "canceled" -> 5
                    "6", "on hiatus", "hiatus" -> 6
                    else -> s.trim().toIntOrNull() ?: 0
                }
                else -> 0
            }
            obj.put("status", code)
        }
    }

    fun scanMangaJson(ctx: Context, treeUriStr: String, query: String): String {
        val treeUri = Uri.parse(treeUriStr)
        val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
        val q = query.trim().lowercase()
        val dirs = listChildren(ctx, treeUri, rootDocId).filter { it.isDir }
        val items = ArrayList<JSONObject>()
        for (dir in dirs) {
            val children = listChildren(ctx, treeUri, dir.docId)
            val obj = JSONObject()
            obj.put("url", dir.uri.toString())
            obj.put("title", dir.name)
            obj.put("thumbnail_url", findCoverUri(ctx, treeUri, children))
            children.firstOrNull { !it.isDir && it.name.equals("details.json", ignoreCase = true) }?.let { det ->
                readText(ctx, det.uri)?.let { applyDetailsJson(it, obj) }
            }
            if (q.isEmpty() || obj.optString("title").lowercase().contains(q)) {
                items.add(obj)
            }
        }
        items.sortWith { a, b -> naturalCompare(a.optString("title"), b.optString("title")) }
        val arr = JSONArray()
        for (it in items) arr.put(it)
        return arr.toString()
    }

    fun scanChaptersJson(ctx: Context, mangaDocUriStr: String): String {
        val mangaUri = Uri.parse(mangaDocUriStr)
        val docId = DocumentsContract.getDocumentId(mangaUri)
        val children = listChildren(ctx, mangaUri, docId)
            .filter { it.isDir || isArchiveName(it.name) }
            .sortedWith { a, b -> naturalCompare(stripExt(b.name), stripExt(a.name)) }
        val total = children.size
        val arr = JSONArray()
        for ((i, ch) in children.withIndex()) {
            val label = if (ch.isDir) ch.name else stripExt(ch.name)
            val num = parseChapterNumber(label, (total - i).toFloat())
            val obj = JSONObject()
            obj.put("url", ch.uri.toString())
            obj.put("name", label)
            obj.put("chapter_number", num.toDouble())
            obj.put("date_upload", ch.lastModified)
            obj.put("source_order", i)
            obj.put("downloaded_path", ch.uri.toString())
            arr.put(obj)
        }
        return arr.toString()
    }

    fun listPagesJson(ctx: Context, chapterDocUriStr: String): String {
        val chapterUri = Uri.parse(chapterDocUriStr)
        var isDir = false
        try {
            ctx.contentResolver.query(
                chapterUri,
                arrayOf(DocumentsContract.Document.COLUMN_MIME_TYPE),
                null,
                null,
                null,
            )?.use { c ->
                if (c.moveToFirst()) {
                    isDir = c.getString(0) == DIR_MIME
                }
            }
        } catch (_: Throwable) {
        }
        val arr = JSONArray()
        if (isDir) {
            val docId = DocumentsContract.getDocumentId(chapterUri)
            val imgs = listChildren(ctx, chapterUri, docId)
                .filter { !it.isDir && isImageName(it.name) }
                .sortedWith { a, b -> naturalCompare(a.name, b.name) }
            for ((i, img) in imgs.withIndex()) {
                val u = img.uri.toString()
                val obj = JSONObject()
                obj.put("index", i)
                obj.put("url", u)
                obj.put("image_url", u)
                arr.put(obj)
            }
        } else {
            val names = listArchiveImageNames(ctx, chapterUri)
            for ((i, entry) in names.withIndex()) {
                val u = "safcbz://$chapterDocUriStr#$entry"
                val obj = JSONObject()
                obj.put("index", i)
                obj.put("url", u)
                obj.put("image_url", u)
                arr.put(obj)
            }
        }
        return arr.toString()
    }

    fun readImageBytes(ctx: Context, uriStr: String): ByteArray? {
        return try {
            if (uriStr.startsWith("safcbz://")) {
                val rest = uriStr.removePrefix("safcbz://")
                val hash = rest.lastIndexOf('#')
                if (hash <= 0) return null
                val archiveUri = Uri.parse(rest.substring(0, hash))
                val target = rest.substring(hash + 1)
                ctx.contentResolver.openInputStream(archiveUri)?.use { raw ->
                    ZipInputStream(raw.buffered()).use { zis ->
                        while (true) {
                            val e = zis.nextEntry ?: break
                            if (e.name == target) {
                                val out = ByteArrayOutputStream()
                                zis.copyTo(out)
                                return out.toByteArray()
                            }
                            zis.closeEntry()
                        }
                    }
                }
                null
            } else {
                val uri = Uri.parse(uriStr)
                ctx.contentResolver.openInputStream(uri)?.use { it.readBytes() }
            }
        } catch (_: Throwable) {
            null
        }
    }
}
