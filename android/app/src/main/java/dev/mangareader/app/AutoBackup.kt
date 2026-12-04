package dev.mangareader.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.util.Log
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Saves a backup of the library on a schedule, into the folder the person picked.
 * Android keeps the timing, so it also runs with the app closed. A backup needs only
 * the database, so the job writes it straight away without starting the app.
 */
object AutoBackup {
    private const val TAG = "AutoBackup"
    private const val JOB_ID = 4110
    private const val PREFS = "auto_backup"
    private const val PREFIX = "holo_manga_auto_"

    /** `holo_manga_auto_2026-12-04_09-05.tachibk`: the date leads, so names sort by age. */
    fun fileName(at: Date): String =
        PREFIX + SimpleDateFormat("yyyy-MM-dd_HH-mm", Locale.US).format(at) + ".tachibk"

    /** The automatic backups to delete so only the newest [keep] remain; nothing else is touched. */
    fun toDelete(names: List<String>, keep: Int): List<String> {
        val ours = names.filter { it.startsWith(PREFIX) && it.endsWith(".tachibk") }.sorted()
        return ours.take((ours.size - keep).coerceAtLeast(0))
    }

    /** How often the job runs, or null for no job (off, or nowhere to put the files). */
    fun periodMs(hours: Int, folder: String): Long? =
        if (hours <= 0 || folder.isEmpty()) null else hours * 3_600_000L

    fun schedule(ctx: Context, hours: Int, folder: String, keep: Int) {
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit()
            .putString("folder", folder).putInt("keep", keep).apply()
        val js = ctx.getSystemService(JobScheduler::class.java) ?: return
        val period = periodMs(hours, folder)
        if (period == null) {
            js.cancel(JOB_ID)
            return
        }
        // Scheduling again restarts the clock, so only a new interval is passed on.
        if (js.getPendingJob(JOB_ID)?.intervalMillis == period) return
        val job = JobInfo.Builder(JOB_ID, ComponentName(ctx, AutoBackupJob::class.java))
            .setPeriodic(period)
            .setPersisted(true)
            .build()
        val ok = runCatching { js.schedule(job) == JobScheduler.RESULT_SUCCESS }.getOrDefault(false)
        Log.i(TAG, "every ${hours}h scheduled=$ok")
    }

    /** Writes one backup into the folder and deletes the oldest beyond the limit. */
    fun run(ctx: Context): Boolean {
        val prefs = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val folder = prefs.getString("folder", "") ?: ""
        val keep = prefs.getInt("keep", 5)
        if (folder.isEmpty()) return false
        val tmp = File(ctx.cacheDir, "auto_backup.tachibk")
        try {
            val titles = nativeWriteBackup(File(ctx.filesDir, "manga.db").absolutePath, tmp.absolutePath)
            if (titles < 0) return false
            val tree = Uri.parse(folder)
            val cr = ctx.contentResolver
            val treeId = DocumentsContract.getTreeDocumentId(tree)
            val parent = DocumentsContract.buildDocumentUriUsingTree(tree, treeId)
            val doc = DocumentsContract.createDocument(cr, parent, "application/octet-stream", fileName(Date()))
                ?: return false
            cr.openOutputStream(doc)?.use { out -> tmp.inputStream().use { it.copyTo(out) } }
            val children = mutableMapOf<String, String>()
            cr.query(
                DocumentsContract.buildChildDocumentsUriUsingTree(tree, treeId),
                arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID, DocumentsContract.Document.COLUMN_DISPLAY_NAME),
                null, null, null,
            )?.use { c -> while (c.moveToNext()) children[c.getString(1)] = c.getString(0) }
            for (name in toDelete(children.keys.toList(), keep)) {
                val id = children[name] ?: continue
                runCatching { DocumentsContract.deleteDocument(cr, DocumentsContract.buildDocumentUriUsingTree(tree, id)) }
            }
            Log.i(TAG, "saved $titles titles")
            return true
        } catch (t: Throwable) {
            Log.w(TAG, "failed: ${t.message}")
            return false
        } finally {
            tmp.delete()
        }
    }

    @JvmStatic external fun nativeWriteBackup(dbPath: String, out: String): Int
}

class AutoBackupJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        Thread {
            System.loadLibrary("mangareader")
            AutoBackup.run(applicationContext)
            jobFinished(params, false)
        }.start()
        return true
    }

    /** Android stopped it early: it tries again later. */
    override fun onStopJob(params: JobParameters): Boolean = true
}
