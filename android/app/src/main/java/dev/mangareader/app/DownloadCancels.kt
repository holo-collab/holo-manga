package dev.mangareader.app

import java.util.concurrent.ConcurrentHashMap

/**
 * Cancelling downloads. A job takes a ticket when it is queued; cancelling moves the
 * chapter's counter on, so that job sees it is cancelled while a download queued again
 * afterwards takes a fresh ticket and runs.
 */
class DownloadCancels {
    private val gen = ConcurrentHashMap<Long, Int>()

    fun ticket(chapterId: Long): Int = gen[chapterId] ?: 0

    fun cancel(chapterId: Long) {
        gen.merge(chapterId, 1, Int::plus)
    }

    fun isCancelled(chapterId: Long, ticket: Int): Boolean = (gen[chapterId] ?: 0) != ticket
}

/** Thrown inside a download when it has been cancelled. */
class DownloadCancelled : RuntimeException("Cancelled")
