package dev.mangareader.app

import android.app.job.JobInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TrackingJobTest {
    @Test fun the_job_waits_for_any_network_and_has_its_own_id() {
        val p = TrackingJob.plan(true)!!
        assertEquals(JobInfo.NETWORK_TYPE_ANY, p.networkType)
        assertEquals(4120, p.id)
        assertEquals(4120, TrackingJob.JOB_ID)
        assertNotEquals(4100, p.id)
        assertNotEquals(4110, p.id)
        assertTrue(p.persisted)
    }

    @Test fun off_means_no_job() {
        assertNull(TrackingJob.plan(false))
    }

    @Test fun a_run_gives_up_after_ten_minutes() {
        assertEquals(600_000L, TrackingJob.RUN_LIMIT_MS)
    }

    @Test fun a_run_asks_android_to_come_back_only_while_updates_still_wait() {
        assertTrue(TrackingJob.retryWanted(waiting = true))
        assertFalse(TrackingJob.retryWanted(waiting = false))
        // Out of time always asks again: something was still going.
        assertTrue(TrackingJob.retryAfterTimeout())
    }
}
