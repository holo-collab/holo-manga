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
import android.util.Log

/**
 * The library update notification: a progress bar while the library is being
 * checked ("Checking 12 of 80"), then a summary ("5 new chapters").
 */
class LibraryUpdateNotifier(private val activity: Context) {
    private val nm = activity.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
    private var lastPost = 0L
    private var asked = false
    private data class Last(val done: Int, val total: Int, val title: String, val anime: Boolean)

    init {
        // A new process has no update running: drop a progress bar left behind
        // if the app was closed in the middle of one.
        // (Not while the update service holds it: then the update is alive and this is its notification.)
        if (!UpdateStopReceiver.holdsNotification()) nm.cancel(ID_PROGRESS)
        UiMessages.restore(activity)
        refreshChannels()
    }

    fun refreshChannels() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            nm.createNotificationChannel(
                NotificationChannel(CH_PROGRESS, uiText("Library update progress"), NotificationManager.IMPORTANCE_LOW).apply {
                    setShowBadge(false)
                },
            )
            if (Build.VERSION.SDK_INT >= 36) {
                // Silent DEFAULT-importance channel for Android 16+ Live Updates (status-bar chip,
                // ColorOS Live Alerts, Samsung Now Bar). New ID avoids stale cached LOW importance.
                nm.createNotificationChannel(
                    NotificationChannel(CH_PROGRESS_LIVE, uiText("Library update live progress"), NotificationManager.IMPORTANCE_DEFAULT).apply {
                        setSound(null, null)
                        enableVibration(false)
                        setShowBadge(false)
                    },
                )
            }
            nm.createNotificationChannel(
                NotificationChannel(CH_DONE, uiText("New chapters"), NotificationManager.IMPORTANCE_DEFAULT),
            )
        }
    }

    /** Android 13+ needs permission to post; ask once, the first time an update starts. */
    private fun ensurePermission() {
        if (Build.VERSION.SDK_INT < 33 || asked) return
        asked = true
        if (activity is Activity &&
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED
        ) {
            activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_NOTIFY)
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
            0,
            Intent(activity, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return b.setSmallIcon(R.drawable.ic_stat_sync).setContentIntent(open).setColor(0xFF33B5E5.toInt())
    }

    fun progress(done: Int, total: Int, title: String, anime: Boolean) {
        if (done == 0) ensurePermission()
        last = Last(done, total, title, anime)
        // Android drops updates posted too often; 1 Hz keeps status-bar Live Updates crisp without waking SystemUI.
        val now = SystemClock.elapsedRealtime()
        if (done != 0 && !(total > 0 && done >= total) && now - lastPost < PROGRESS_THROTTLE_MS) return
        lastPost = now
        post(ID_PROGRESS, progressNotification(done, total, title, anime))
    }

    /** The notification the update service shows from its first second (the latest count, or a start-up text). */
    fun foregroundNotification(): Notification {
        val l = last ?: Last(0, 0, "", false)
        return progressNotification(l.done, l.total, l.title, l.anime)
    }

    private fun progressNotification(done: Int, total: Int, title: String, anime: Boolean): Notification {
        val live = Build.VERSION.SDK_INT >= 36
        val b = builder(if (live) CH_PROGRESS_LIVE else CH_PROGRESS)
            .setContentTitle(if (total > 0) progressTitle(done, total, anime) else uiText("Checking for updates"))
            .setContentText(title)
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
                .setShortCriticalText(compactChipText(done, total))
                .addExtras(Bundle().apply { putBoolean(EXTRA_REQUEST_PROMOTED_ONGOING, true) })
        } else {
            b.setProgress(total.coerceAtLeast(1), done, total <= 0)
        }
        val stop = PendingIntent.getBroadcast(
            activity,
            1,
            Intent(activity, UpdateStopReceiver::class.java).setAction(UpdateStopReceiver.ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        @Suppress("DEPRECATION")
        val action = if (Build.VERSION.SDK_INT >= 23) {
            Notification.Action.Builder(android.graphics.drawable.Icon.createWithResource(activity, R.drawable.ic_stat_sync), uiText("Stop"), stop).build()
        } else {
            Notification.Action.Builder(R.drawable.ic_stat_sync, uiText("Stop"), stop).build()
        }
        b.addAction(action)
        if (Build.VERSION.SDK_INT >= 31) b.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
        val n = b.build()
        if (Build.VERSION.SDK_INT >= 36 && done == 0) {
            Log.i(
                "LibraryUpdateNotifier",
                "live update promotable=${n.hasPromotableCharacteristics()} canPostPromoted=${nm.canPostPromotedNotifications()}",
            )
        }
        return n
    }

    fun done(newChapters: Int, updatedManga: Int, failed: Int, titles: String, anime: Boolean, noConnection: Boolean = false, unreached: Int = 0, total: Int = 0, stopped: Boolean = false, checked: Int = 0) {
        last = null
        nm.cancel(ID_PROGRESS)
        val text = doneText(newChapters, updatedManga, failed, parseTitles(titles), anime, noConnection, unreached, total, stopped, checked) ?: return
        val b = builder(CH_DONE)
            .setContentTitle(text.title)
            .setContentText(text.collapsed)
            .setStyle(
                Notification.InboxStyle().also { st ->
                    st.setBigContentTitle(text.title)
                    text.lines.forEach { st.addLine(it) }
                },
            )
            .setAutoCancel(true)
        post(doneId(anime), b.build())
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
        @Volatile private var last: Last? = null

        fun progressTitle(done: Int, total: Int, anime: Boolean): String {
            val text = if (anime) uiText("Checking for new episodes ({done} of {total})")
                else uiText("Checking for new chapters ({done} of {total})")
            return text.replace("{done}", done.toString()).replace("{total}", total.toString())
        }

        fun summaryTitle(newItems: Int, updatedTitles: Int, anime: Boolean): String {
            val text = when {
                newItems == 0 -> if (anime) uiText("No new episodes") else uiText("No new chapters")
                newItems == 1 -> if (anime) uiText("1 new episode") else uiText("1 new chapter")
                updatedTitles > 1 -> if (anime) uiText("{n} new episodes in {titles} anime")
                    else uiText("{n} new chapters in {titles} titles")
                else -> if (anime) uiText("{n} new episodes") else uiText("{n} new chapters")
            }
            return text.replace("{n}", newItems.toString()).replace("{titles}", updatedTitles.toString())
        }

        fun failedLine(failed: Int): String = uiText("{n} couldn't be checked").replace("{n}", failed.toString())

        private fun more(n: Int) = uiText("+{n} more").replace("{n}", n.toString())

        /** One title that got new items, and how many. */
        data class Updated(val title: String, val items: Int)

        /** What the engine sends: one title per line, "count TAB title". */
        fun parseTitles(raw: String): List<Updated> = raw.split('\n').filter { it.isNotBlank() }.map { line ->
            val tab = line.indexOf('\t')
            val n = if (tab > 0) line.substring(0, tab).toIntOrNull() else null
            if (n != null) Updated(line.substring(tab + 1), n) else Updated(line, 0)
        }

        /** "2 new · Title": the count comes first so it survives when the system cuts a long title. */
        fun titleLine(u: Updated): String = if (u.items > 0) uiText("{n} new · {title}").replace("{n}", u.items.toString()).replace("{title}", u.title) else u.title

        const val MAX_LINES = 6
        val CONTINUE_LINE get() = uiText("The rest were not checked")

        data class DoneText(val title: String, val collapsed: String, val lines: List<String>)

        /** The finished-update notification as text, or null when there is nothing to say. */
        fun doneText(
            newItems: Int,
            updatedTitles: Int,
            failed: Int,
            titles: List<Updated>,
            anime: Boolean,
            noConnection: Boolean,
            unreached: Int = 0,
            total: Int = 0,
            stopped: Boolean = false,
            checked: Int = 0,
        ): DoneText? {
            if (noConnection) {
                val line = uiText("No connection")
                return DoneText(uiText("Couldn't check for updates"), line, listOf(line))
            }
            if (stopped) return stoppedText(newItems, updatedTitles, failed, titles, anime, total, checked)
            if (newItems == 0 && failed == 0 && unreached == 0) return null
            val head = if (unreached > 0) {
                uiText("Checked {done} of {total} · connection lost")
                    .replace("{done}", (total - unreached).coerceAtLeast(0).toString()).replace("{total}", total.toString())
            } else {
                summaryTitle(newItems, updatedTitles, anime)
            }
            val lines = ArrayList<String>()
            if (unreached > 0 && newItems > 0) lines.add(summaryTitle(newItems, updatedTitles, anime))
            // The system shows about seven lines in all, so the failure note keeps its own line.
            val room = MAX_LINES - (if (failed > 0) 1 else 0) - (if (unreached > 0) (if (newItems > 0) 2 else 1) else 0)
            if (titles.size <= room) {
                titles.forEach { lines.add(titleLine(it)) }
            } else {
                titles.take(room).forEach { lines.add(titleLine(it)) }
                lines.add(more(titles.size - room))
            }
            if (failed > 0) lines.add(failedLine(failed))
            if (unreached > 0) lines.add(CONTINUE_LINE)
            val collapsed = when {
                unreached > 0 -> CONTINUE_LINE
                titles.isEmpty() -> failedLine(failed)
                titles.size == 1 -> titleLine(titles[0])
                else -> titleLine(titles[0]) + " " + more(titles.size - 1)
            }
            return DoneText(head, collapsed, lines)
        }

        /** The person pressed Stop: how far it got comes first, then what it found. Always worth a notification. */
        private fun stoppedText(newItems: Int, updatedTitles: Int, failed: Int, titles: List<Updated>, anime: Boolean, total: Int, checked: Int): DoneText {
            val head = uiText("Stopped · checked {done} of {total}")
                .replace("{done}", checked.toString()).replace("{total}", total.toString())
            val lines = ArrayList<String>()
            if (newItems > 0) lines.add(summaryTitle(newItems, updatedTitles, anime))
            val room = MAX_LINES - (if (failed > 0) 1 else 0) - (if (newItems > 0) 1 else 0)
            if (titles.size <= room) {
                titles.forEach { lines.add(titleLine(it)) }
            } else {
                titles.take(room).forEach { lines.add(titleLine(it)) }
                lines.add(more(titles.size - room))
            }
            if (failed > 0) lines.add(failedLine(failed))
            val collapsed = when {
                titles.size == 1 -> titleLine(titles[0])
                titles.size > 1 -> titleLine(titles[0]) + " " + more(titles.size - 1)
                failed > 0 -> failedLine(failed)
                else -> summaryTitle(0, 0, anime)
            }
            if (lines.isEmpty()) lines.add(collapsed)
            return DoneText(head, collapsed, lines)
        }

        const val EXTRA_REQUEST_PROMOTED_ONGOING = "android.requestPromotedOngoing"
        private const val CH_PROGRESS = "library_update_progress"
        private const val CH_PROGRESS_LIVE = "library_update_live"
        private const val CH_DONE = "library_update_done"
        private const val PROGRESS_THROTTLE_MS = 1000L
        const val ID_PROGRESS = 4101
        private const val ID_DONE = 4102
        private const val ID_DONE_ANIME = 4103

        /** Compact status-bar chip text (<= 7 chars) for Android 16+ Live Updates. */
        fun compactChipText(done: Int, total: Int): String {
            if (total <= 0) return "..."
            val clamped = done.coerceIn(0, total)
            val ratio = "$clamped/$total"
            return if (ratio.length <= 7) ratio else "${(clamped * 100) / total}%"
        }

        /** Manga and anime summaries each keep their own notification. */
        fun doneId(anime: Boolean) = if (anime) ID_DONE_ANIME else ID_DONE
        const val REQ_NOTIFY = 4103
    }
}
