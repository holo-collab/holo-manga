package dev.mangareader.app

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.SystemClock

/**
 * One notification per chapter being translated: a progress bar while it runs
 * ("Page 3 of 8"), then the result. A failure says why. Tapping either opens
 * the Translations page, where the full log of that run is kept.
 */
class TranslateNotifier(private val activity: Activity) {
    private val nm = activity.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private val lastPost = HashMap<Long, Long>()
    private var asked = false

    init {
        UiMessages.restore(activity)
        refreshChannels()
        // A new process has nothing running: drop progress bars left behind
        // when the app was closed in the middle of a translation.
        runCatching {
            nm.activeNotifications
                .filter { it.notification.channelId == CH_RUNNING || it.notification.channelId == CH_RUNNING_LIVE }
                .forEach { nm.cancel(it.id) }
        }
    }

    fun refreshChannels() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            nm.createNotificationChannel(
                NotificationChannel(CH_RUNNING, uiText("Translation progress"), NotificationManager.IMPORTANCE_LOW).apply {
                    setShowBadge(false)
                },
            )
            if (Build.VERSION.SDK_INT >= 36) {
                nm.createNotificationChannel(
                    NotificationChannel(CH_RUNNING_LIVE, uiText("Translation live progress"), NotificationManager.IMPORTANCE_DEFAULT).apply {
                        setSound(null, null)
                        enableVibration(false)
                        setShowBadge(false)
                    },
                )
            }
            nm.createNotificationChannel(
                NotificationChannel(CH_RESULT, uiText("Translation results"), NotificationManager.IMPORTANCE_DEFAULT),
            )
        }
    }

    private fun ensurePermission() {
        if (Build.VERSION.SDK_INT < 33 || asked) return
        asked = true
        if (activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), LibraryUpdateNotifier.REQ_NOTIFY)
        }
    }

    private fun builder(channel: String): Notification.Builder {
        val b = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(activity, channel)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(activity)
        }
        val open = PendingIntent.getActivity(
            activity,
            REQ_OPEN,
            Intent(activity, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(EXTRA_OPEN, true),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return b.setSmallIcon(R.drawable.ic_stat_translate).setContentIntent(open).setColor(0xFF33B5E5.toInt())
    }

    fun show(chapterId: Long, title: String, text: String, active: Boolean, done: Int, total: Int) {
        ensurePermission()
        val id = idFor(chapterId)
        if (active) {
            // Android drops updates posted too often; 1 Hz keeps Live Updates smooth without extra wakes.
            val now = SystemClock.elapsedRealtime()
            if (done != 0 && !(total > 0 && done >= total) && now - (lastPost[chapterId] ?: 0L) < 1000L) return
            lastPost[chapterId] = now
            val live = Build.VERSION.SDK_INT >= 36
            val b = builder(if (live) CH_RUNNING_LIVE else CH_RUNNING)
                .setContentTitle(title)
                .setContentText(text)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
            if (Build.VERSION.SDK_INT >= 36) {
                val style = Notification.ProgressStyle()
                if (total > 0) {
                    val max = total.coerceAtLeast(1)
                    style.setStyledByProgress(true)
                        .setProgressSegments(listOf(Notification.ProgressStyle.Segment(max).setColor(0xFF33B5E5.toInt())))
                        .setProgress(done.coerceIn(0, max))
                } else {
                    style.setProgressIndeterminate(true)
                }
                b.setStyle(style)
                    .setShortCriticalText(LibraryUpdateNotifier.compactChipText(done, total))
                    .addExtras(Bundle().apply { putBoolean(LibraryUpdateNotifier.EXTRA_REQUEST_PROMOTED_ONGOING, true) })
            } else {
                b.setProgress(total.coerceAtLeast(1), done, total == 0)
            }
            post(id, b.build())
        } else {
            lastPost.remove(chapterId)
            nm.cancel(id)
            val n = builder(CH_RESULT)
                .setContentTitle(title)
                .setContentText(text)
                .setStyle(Notification.BigTextStyle().bigText(text))
                .setAutoCancel(true)
                .build()
            post(id, n)
        }
    }

    fun gone(chapterId: Long) {
        lastPost.remove(chapterId)
        nm.cancel(idFor(chapterId))
    }

    private fun post(id: Int, n: Notification) {
        if (Build.VERSION.SDK_INT >= 33 &&
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            return
        }
        runCatching { nm.notify(id, n) }
    }

    companion object {
        const val EXTRA_OPEN = "open_translations"
        private const val CH_RUNNING = "translate_progress"
        private const val CH_RUNNING_LIVE = "translate_progress_live"
        private const val CH_RESULT = "translate_result"
        private const val REQ_OPEN = 4201

        /** Kept clear of the library update notification's ids (4101, 4102). */
        fun idFor(chapterId: Long): Int = 0x5000_0000 or (chapterId and 0x0FFF_FFFF).toInt()
    }
}
