package dev.mangareader.app

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.util.Log

/**
 * Checks the library for new chapters and episodes on a schedule. Android's job
 * scheduler keeps the timing, so a check also runs with the app closed: then a
 * [BackgroundHost] starts the engine without its window.
 */
object AutoUpdate {
    private const val TAG = "AutoUpdate"
    private const val JOB_ID = 4100

    /** How often, and what the phone must be doing first. */
    data class Plan(val periodMs: Long, val wifiOnly: Boolean, val charging: Boolean) {
        companion object {
            fun of(hours: Int, wifiOnly: Boolean, charging: Boolean): Plan? =
                if (hours <= 0) null else Plan(hours * 3_600_000L, wifiOnly, charging)
        }
    }

    /** Scheduling again restarts the clock, so only a real change is passed on. */
    fun needsSchedule(current: Plan?, wanted: Plan): Boolean = current != wanted

    @Volatile private var running: Pair<JobService, JobParameters>? = null
    @Volatile private var host: BackgroundHost? = null

    fun schedule(ctx: Context, hours: Int, wifiOnly: Boolean, charging: Boolean) {
        val js = ctx.getSystemService(JobScheduler::class.java) ?: return
        val plan = Plan.of(hours, wifiOnly, charging)
        if (plan == null) {
            js.cancel(JOB_ID)
            return
        }
        @Suppress("DEPRECATION")
        val current = js.getPendingJob(JOB_ID)?.let {
            Plan(it.intervalMillis, it.networkType == JobInfo.NETWORK_TYPE_UNMETERED, it.isRequireCharging)
        }
        if (!needsSchedule(current, plan)) return
        val job = JobInfo.Builder(JOB_ID, ComponentName(ctx, AutoUpdateJob::class.java))
            .setPeriodic(plan.periodMs)
            .setRequiredNetworkType(if (wifiOnly) JobInfo.NETWORK_TYPE_UNMETERED else JobInfo.NETWORK_TYPE_ANY)
            .setRequiresCharging(charging)
            .setPersisted(true)
            .build()
        val ok = runCatching { js.schedule(job) == JobScheduler.RESULT_SUCCESS }.getOrDefault(false)
        Log.i(TAG, "every ${hours}h wifiOnly=$wifiOnly charging=$charging scheduled=$ok")
    }

    /** Android's schedule came due. */
    fun start(job: JobService, params: JobParameters) {
        running = job to params
        if (!hasNetwork(job)) {
            // Nothing to check with: try again later, with Android's back-off, instead of failing every title.
            Log.i(TAG, "no network, retry later")
            running = null
            job.jobFinished(params, true)
            return
        }
        if (MainActivity.live) {
            // The app is open: its engine and extensions are ready.
            nativeAutoUpdateNow()
        } else {
            val h = host ?: BackgroundHost(job.applicationContext).also { host = it }
            h.start()
        }
    }

    /** Both sides are checked: Android may let the phone sleep again. */
    fun finished(retry: Boolean = false) {
        val (job, params) = running ?: return
        running = null
        Log.i(TAG, "finished retry=$retry")
        job.jobFinished(params, retry)
    }

    /** True when the phone has any network at all (a network that fails Google's own check may still work). */
    private fun hasNetwork(ctx: Context): Boolean {
        val cm = ctx.getSystemService(Context.CONNECTIVITY_SERVICE) as? android.net.ConnectivityManager ?: return true
        val caps = cm.activeNetwork?.let { cm.getNetworkCapabilities(it) } ?: return false
        return caps.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET)
    }

    /** Android ended the job early (time up, Wi-Fi gone); checkpoint progress and try remaining titles later. */
    fun stopped() {
        running = null
        runCatching { nativePauseAutoUpdate() }
    }

    external fun nativeAutoUpdateNow()
    external fun nativePauseAutoUpdate()
}

class AutoUpdateJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        AutoUpdate.start(this, params)
        return true
    }

    override fun onStopJob(params: JobParameters): Boolean {
        AutoUpdate.stopped()
        return true
    }
}
