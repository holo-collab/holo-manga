package dev.mangareader.app

import android.content.Context
import android.os.Handler
import android.os.Looper
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

/**
 * Stands in for the app's window while an automatic update runs with the app closed:
 * it loads the extensions, answers the engine's chapter requests and posts the usual
 * update notifications. The engine sends it nothing else.
 */
class BackgroundHost(private val ctx: Context) {
    private val ext = ExtensionHost(ctx)
    private val notifier = LibraryUpdateNotifier(ctx)
    private val main = Handler(Looper.getMainLooper())
    private val lanes = ConcurrentHashMap<Long, ThreadPoolExecutor>()

    fun start() {
        Thread {
            nativeStartBackground(this, ctx.filesDir.absolutePath)
            nativeSourcesLoaded(ext.reloadExtensions())
            AutoUpdate.nativeAutoUpdateNow()
        }.start()
    }

    // One lane per site, as in the app, so each site's own speed limit holds.
    private fun lane(sourceId: Long) = lanes.computeIfAbsent(sourceId) {
        ThreadPoolExecutor(
            ExtensionHost.UPDATES_PER_SOURCE, ExtensionHost.UPDATES_PER_SOURCE,
            30L, TimeUnit.SECONDS, LinkedBlockingQueue(),
        ).apply { allowCoreThreadTimeOut(true) }
    }

    fun onFetchChapters(sourceId: Long, mangaUrl: String, background: Boolean) {
        lane(sourceId).execute {
            val (json, err) = ext.fetchChapters(sourceId, mangaUrl)
            nativeChaptersLoaded(sourceId, mangaUrl, json, err)
        }
    }

    fun onLibraryUpdateProgress(done: Int, total: Int, title: String, anime: Boolean) {
        main.post { notifier.progress(done, total, title, anime) }
    }

    fun onLibraryUpdateDone(newChapters: Int, updatedManga: Int, failed: Int, titles: String, anime: Boolean) {
        main.post { notifier.done(newChapters, updatedManga, failed, titles, anime) }
    }

    fun onAutoUpdateFinished() = AutoUpdate.finished()

    fun onScheduleAutoUpdate(hours: Int, wifiOnly: Boolean, charging: Boolean) =
        AutoUpdate.schedule(ctx, hours, wifiOnly, charging)

    private external fun nativeStartBackground(host: BackgroundHost, dataDir: String)
    private external fun nativeSourcesLoaded(json: String)
    private external fun nativeChaptersLoaded(sourceId: Long, mangaUrl: String, json: String, error: String)

    companion object {
        init {
            System.loadLibrary("mangareader")
        }
    }
}
