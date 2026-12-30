package dev.mangareader.app

import android.Manifest
import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.Icon
import android.os.Build
import android.os.Bundle
import android.util.Log
import org.json.JSONArray

/**
 * Schedules zero-server anime airing countdown alerts with `AlarmManager.setAndAllowWhileIdle`
 * (no `SCHEDULE_EXACT_ALARM`, 0.0% idle CPU). On Android 16+ (API 36+) posts a promoted Live Update
 * with an OS-rendered countdown chronometer (`setUsesChronometer` + `setChronometerCountDown`);
 * on Android 8–15 falls back to a standard reminder notification.
 */
object AiringAlertScheduler {
    private const val TAG = "AiringAlert"
    private const val PREFS = "holo_airing_alerts"
    private const val KEY_JSON = "alerts_json"
    private const val CH_AIRING = "anime_airing"
    private const val CH_AIRING_LIVE = "anime_airing_live"
    private const val MAX_ALERTS = 8
    const val JOB_ID_RESCHEDULE = 4130
    const val ACTION_FIRE = "dev.mangareader.app.AIRING_FIRE"
    const val ACTION_DISMISS = "dev.mangareader.app.AIRING_DISMISS"
    private const val EXTRA_ANILIST_ID = "anilist_id"
    private const val EXTRA_TITLE = "title"
    private const val EXTRA_EPISODE = "episode"
    private const val EXTRA_AIRING_AT = "airing_at"
    private const val EXTRA_LEAD_MINS = "lead_mins"
    private const val EXTRA_NOTIF_ID = "notif_id"

    data class Alert(
        val mangaId: Long,
        val anilistId: Long,
        val title: String,
        val episode: Int,
        val airingAtSec: Long,
        val leadMins: Int,
    ) {
        val airingAtMs: Long get() = airingAtSec * 1000L
        val triggerAtMs: Long get() = airingAtMs - leadMins.coerceAtLeast(1) * 60_000L
        val expireAtMs: Long get() = airingAtMs + 15 * 60_000L
    }

    /** Parses either camelCase or snake_case JSON emitted from Rust `serde_json::to_string`. */
    fun parseAlerts(raw: String): List<Alert> {
        if (raw.isBlank()) return emptyList()
        val out = ArrayList<Alert>()
        runCatching {
            val arr = JSONArray(raw)
            for (i in 0 until arr.length()) {
                val o = arr.optJSONObject(i) ?: continue
                val title = o.optString("title").trim()
                if (title.isEmpty()) continue
                val airingAt = if (o.has("airingAt")) o.optLong("airingAt") else o.optLong("airing_at")
                val leadMins = if (o.has("leadMins")) o.optInt("leadMins", 30) else o.optInt("lead_mins", 30)
                if (airingAt <= 0L || leadMins <= 0) continue
                out.add(
                    Alert(
                        mangaId = if (o.has("mangaId")) o.optLong("mangaId") else o.optLong("manga_id"),
                        anilistId = if (o.has("anilistId")) o.optLong("anilistId") else o.optLong("anilist_id"),
                        title = title,
                        episode = o.optInt("episode", 1),
                        airingAtSec = airingAt,
                        leadMins = leadMins,
                    ),
                )
            }
        }
        return out
    }

    fun shouldShowNow(a: Alert, nowMs: Long): Boolean = nowMs >= a.triggerAtMs && nowMs <= a.expireAtMs

    fun shouldSchedule(a: Alert, nowMs: Long): Boolean = a.triggerAtMs > nowMs

    /** Earliest latency (ms) until the next scheduled alert, for the reboot-persisted fallback job. */
    fun nextPersistLatencyMs(alerts: List<Alert>, nowMs: Long): Long? =
        alerts.filter { shouldSchedule(it, nowMs) }
            .minOfOrNull { (it.triggerAtMs - nowMs).coerceAtLeast(0L) }

    fun notifIdFor(anilistId: Long, episode: Int): Int =
        0x4200_0000 or (((anilistId * 31L + episode) and 0x00FF_FFFFL).toInt())

    fun sync(ctx: Context, json: String, nowMs: Long = System.currentTimeMillis()) {
        val am = ctx.getSystemService(Context.ALARM_SERVICE) as? AlarmManager ?: return
        cancelAllAlarms(ctx, am)
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(KEY_JSON, json).apply()

        val alerts = parseAlerts(json)
            .filter { it.expireAtMs > nowMs }
            .sortedBy { it.airingAtSec }
            .take(MAX_ALERTS)
        if (alerts.isEmpty()) {
            schedulePersistedFallback(ctx, emptyList(), nowMs)
            return
        }
        ensureChannels(ctx)
        var slot = 0
        for (a in alerts) {
            if (shouldShowNow(a, nowMs)) {
                showNotification(ctx, a, nowMs)
            } else if (shouldSchedule(a, nowMs)) {
                val pi = firePendingIntent(ctx, slot++, a)
                runCatching {
                    am.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, a.triggerAtMs, pi)
                }.onFailure { Log.w(TAG, "failed to schedule airing alarm for ${a.title}", it) }
            }
        }
        schedulePersistedFallback(ctx, alerts, nowMs)
        Log.i(TAG, "synced ${alerts.size} airing alerts ($slot scheduled)")
    }

    /**
     * Persists a lightweight [JobScheduler] wakeup across device reboots (without needing a
     * `BOOT_COMPLETED` BroadcastReceiver) so pending airing alerts survive phone restarts with
     * zero boot-time wakeups when no episode is airing soon.
     */
    private fun schedulePersistedFallback(ctx: Context, alerts: List<Alert>, nowMs: Long) {
        val js = ctx.getSystemService(JobScheduler::class.java) ?: return
        val latencyMs = nextPersistLatencyMs(alerts, nowMs)
        if (latencyMs == null) {
            js.cancel(JOB_ID_RESCHEDULE)
            return
        }
        val job = JobInfo.Builder(JOB_ID_RESCHEDULE, ComponentName(ctx, AiringAlertRescheduleJob::class.java))
            .setPersisted(true)
            .setMinimumLatency(latencyMs)
            .setOverrideDeadline(latencyMs + 15 * 60_000L)
            .build()
        runCatching { js.schedule(job) }
            .onFailure { Log.w(TAG, "failed to schedule persisted airing reschedule job", it) }
    }

    fun rescheduleFromPrefs(ctx: Context) {
        val raw = ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_JSON, "") ?: ""
        if (raw.isNotBlank()) sync(ctx, raw)
    }

    private fun cancelAllAlarms(ctx: Context, am: AlarmManager) {
        for (slot in 0 until MAX_ALERTS) {
            val i = Intent(ctx, AiringAlertReceiver::class.java).setAction(ACTION_FIRE)
            val pi = PendingIntent.getBroadcast(
                ctx,
                6200 + slot,
                i,
                PendingIntent.FLAG_NO_CREATE or PendingIntent.FLAG_IMMUTABLE,
            )
            if (pi != null) {
                am.cancel(pi)
                pi.cancel()
            }
        }
    }

    private fun firePendingIntent(ctx: Context, slot: Int, a: Alert): PendingIntent {
        val i = Intent(ctx, AiringAlertReceiver::class.java)
            .setAction(ACTION_FIRE)
            .putExtra(EXTRA_ANILIST_ID, a.anilistId)
            .putExtra(EXTRA_TITLE, a.title)
            .putExtra(EXTRA_EPISODE, a.episode)
            .putExtra(EXTRA_AIRING_AT, a.airingAtSec)
            .putExtra(EXTRA_LEAD_MINS, a.leadMins)
        return PendingIntent.getBroadcast(
            ctx,
            6200 + slot,
            i,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    fun ensureChannels(ctx: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.createNotificationChannel(
            NotificationChannel(CH_AIRING, uiText("Anime airing alerts"), NotificationManager.IMPORTANCE_DEFAULT),
        )
        if (Build.VERSION.SDK_INT >= 36) {
            nm.createNotificationChannel(
                NotificationChannel(CH_AIRING_LIVE, uiText("Anime airing live countdown"), NotificationManager.IMPORTANCE_DEFAULT).apply {
                    setSound(null, null)
                    enableVibration(false)
                    setShowBadge(false)
                },
            )
        }
    }

    fun showNotification(ctx: Context, a: Alert, nowMs: Long = System.currentTimeMillis()) {
        if (Build.VERSION.SDK_INT >= 33 &&
            ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        ensureChannels(ctx)
        val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val id = notifIdFor(a.anilistId, a.episode)
        val open = PendingIntent.getActivity(
            ctx,
            id,
            Intent(ctx, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val body = if (a.airingAtMs > nowMs) {
            uiText("Episode {ep} airing soon").replace("{ep}", a.episode.toString())
        } else {
            uiText("Episode {ep} is airing now").replace("{ep}", a.episode.toString())
        }

        if (Build.VERSION.SDK_INT >= 36) {
            val dismissPi = PendingIntent.getBroadcast(
                ctx,
                id xor 0x1000,
                Intent(ctx, AiringAlertReceiver::class.java)
                    .setAction(ACTION_DISMISS)
                    .putExtra(EXTRA_NOTIF_ID, id),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            val dismissAction = Notification.Action.Builder(
                Icon.createWithResource(ctx, R.drawable.ic_stat_bell),
                uiText("Dismiss"),
                dismissPi,
            ).build()
            val timeoutMs = (a.expireAtMs - nowMs).coerceAtLeast(60_000L)
            val b = Notification.Builder(ctx, CH_AIRING_LIVE)
                .setSmallIcon(R.drawable.ic_stat_bell)
                .setContentIntent(open)
                .setColor(0xFF33B5E5.toInt())
                .setContentTitle(a.title)
                .setContentText(body)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setTimeoutAfter(timeoutMs)
                .setShortCriticalText("Ep ${a.episode}")
                .addAction(dismissAction)
                .addExtras(Bundle().apply { putBoolean(LibraryUpdateNotifier.EXTRA_REQUEST_PROMOTED_ONGOING, true) })
            if (a.airingAtMs > nowMs) {
                b.setWhen(a.airingAtMs)
                    .setShowWhen(true)
                    .setUsesChronometer(true)
                    .setChronometerCountDown(true)
            }
            val n = b.build()
            Log.i(
                TAG,
                "live airing promotable=${n.hasPromotableCharacteristics()} canPostPromoted=${nm.canPostPromotedNotifications()} ep=${a.episode}",
            )
            runCatching { nm.notify(id, n) }
        } else {
            val b = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                Notification.Builder(ctx, CH_AIRING)
            } else {
                @Suppress("DEPRECATION")
                Notification.Builder(ctx)
            }
            val n = b.setSmallIcon(R.drawable.ic_stat_bell)
                .setContentIntent(open)
                .setColor(0xFF33B5E5.toInt())
                .setContentTitle(a.title)
                .setContentText(body)
                .setAutoCancel(true)
                .build()
            runCatching { nm.notify(id, n) }
        }
    }

    fun handleBroadcast(ctx: Context, intent: Intent) {
        when (intent.action) {
            ACTION_FIRE -> {
                val title = intent.getStringExtra(EXTRA_TITLE) ?: return
                val a = Alert(
                    mangaId = 0L,
                    anilistId = intent.getLongExtra(EXTRA_ANILIST_ID, 0L),
                    title = title,
                    episode = intent.getIntExtra(EXTRA_EPISODE, 1),
                    airingAtSec = intent.getLongExtra(EXTRA_AIRING_AT, 0L),
                    leadMins = intent.getIntExtra(EXTRA_LEAD_MINS, 30),
                )
                val now = System.currentTimeMillis()
                if (now <= a.expireAtMs) {
                    showNotification(ctx, a, now)
                }
            }
            ACTION_DISMISS -> {
                val id = intent.getIntExtra(EXTRA_NOTIF_ID, 0)
                if (id != 0) {
                    val nm = ctx.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
                    nm.cancel(id)
                }
            }
        }
    }
}

class AiringAlertReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        AiringAlertScheduler.handleBroadcast(context.applicationContext, intent)
    }
}

/**
 * Reboot-persisted [JobService] that restores any pending anime airing alarms/notifications
 * without requiring a `BOOT_COMPLETED` broadcast receiver.
 */
class AiringAlertRescheduleJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        AiringAlertScheduler.rescheduleFromPrefs(applicationContext)
        return false
    }

    override fun onStopJob(params: JobParameters): Boolean = false
}
