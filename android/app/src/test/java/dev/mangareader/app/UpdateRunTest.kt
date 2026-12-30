package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class UpdateRunTest {
    @Test fun firstProgressStartsTheService_laterOnesDoNot() {
        val r = UpdateRun()
        assertEquals(UpdateRun.Step.START_SERVICE, r.progress(0, 136))
        assertEquals(UpdateRun.Step.NONE, r.progress(1, 136))
        assertEquals(UpdateRun.Step.NONE, r.progress(2, 136))
        assertTrue(r.active)
    }

    @Test fun theLastProgressBeforeTheEndDoesNotStartAnything() {
        val r = UpdateRun()
        assertEquals(UpdateRun.Step.NONE, r.progress(5, 5))
        assertFalse(r.active)
    }

    @Test fun finishingStopsTheServiceOnce() {
        val r = UpdateRun()
        r.progress(0, 10)
        assertEquals(UpdateRun.Step.STOP_SERVICE, r.finished())
        assertEquals(UpdateRun.Step.NONE, r.finished())
        assertFalse(r.active)
    }

    @Test fun aSecondUpdateAfterTheFirstStartsTheServiceAgain() {
        val r = UpdateRun()
        r.progress(0, 10); r.finished()
        assertEquals(UpdateRun.Step.START_SERVICE, r.progress(0, 4))
    }

    @Test fun theStopButtonAsksTheEngineToStop_andTheServiceEndsWhenItAnswers() {
        val r = UpdateRun()
        r.progress(0, 10); r.progress(3, 10)
        assertEquals(UpdateRun.Step.STOP_ENGINE, r.stopTapped())
        assertTrue("still active until the engine says done", r.active)
        assertEquals(UpdateRun.Step.STOP_SERVICE, r.finished())
    }

    @Test fun stopTappedWithNothingRunningDoesNothing() {
        assertEquals(UpdateRun.Step.NONE, UpdateRun().stopTapped())
    }

    @Test fun sweepingTheAppAwayStopsTheEngineAndTheServiceAtOnce() {
        val r = UpdateRun()
        r.progress(0, 10)
        assertEquals(UpdateRun.Step.STOP_ENGINE_AND_SERVICE, r.taskRemoved())
        assertFalse(r.active)
        assertEquals(UpdateRun.Step.NONE, r.taskRemoved())
    }

    @Test fun androidsTimeLimitEndsTheRunTheSameWay() {
        val r = UpdateRun()
        r.progress(0, 10)
        assertEquals(UpdateRun.Step.STOP_ENGINE_AND_SERVICE, r.timeout())
        assertFalse(r.active)
    }

    @Test fun theWindowGoingAwayKeepsTheWorkersWhileTheUpdateRuns() {
        val r = UpdateRun()
        assertFalse(r.keepWorkersAfterWindowCloses())
        r.progress(0, 10)
        assertTrue(r.keepWorkersAfterWindowCloses())
        r.finished()
        assertFalse(r.keepWorkersAfterWindowCloses())
    }

    @Test fun serviceStartingAfterTheRunEndedStopsAtOnce() {
        val r = UpdateRun()
        r.progress(0, 10); r.finished()
        assertFalse(r.serviceShouldStay())
        r.progress(0, 3)
        assertTrue(r.serviceShouldStay())
    }

    @Test fun aRefusedServiceStartNeverCrashesTheRun() {
        // Android 12+ refuses a foreground service from a background job: the update then runs inside its job as before.
        val r = UpdateRun()
        r.progress(0, 10)
        assertFalse(UpdateRun.tryStart { throw IllegalStateException("ForegroundServiceStartNotAllowedException") })
        assertTrue("the run itself carries on", r.active)
        assertEquals(UpdateRun.Step.STOP_SERVICE, r.finished())
    }

    @Test fun anAcceptedServiceStartIsReported() {
        assertTrue(UpdateRun.tryStart { })
    }

    @Test fun backgroundProgressNeverNeedsServiceStart() {
        val r = UpdateRun()
        assertFalse(r.active)
        assertEquals(UpdateRun.Step.NONE, r.finished())
        assertEquals(UpdateRun.Step.NONE, r.stopTapped())
    }
}
