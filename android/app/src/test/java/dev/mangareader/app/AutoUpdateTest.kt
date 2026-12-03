package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AutoUpdateTest {
    private val daily = AutoUpdate.Plan(24 * 3_600_000L, wifiOnly = true, charging = false)

    @Test
    fun anUnchangedScheduleIsLeftRunning() {
        // Scheduling again restarts the clock, so a check that keeps being put off never runs.
        assertFalse(AutoUpdate.needsSchedule(daily, daily))
    }

    @Test
    fun aChangeOrNoJobIsScheduled() {
        assertTrue(AutoUpdate.needsSchedule(null, daily))
        assertTrue(AutoUpdate.needsSchedule(daily, daily.copy(charging = true)))
        assertTrue(AutoUpdate.needsSchedule(daily, daily.copy(periodMs = 12 * 3_600_000L)))
    }

    @Test
    fun hoursBecomeThePeriod() {
        assertEquals(daily, AutoUpdate.Plan.of(24, wifiOnly = true, charging = false))
        assertEquals(null, AutoUpdate.Plan.of(0, wifiOnly = true, charging = false))
    }
}
