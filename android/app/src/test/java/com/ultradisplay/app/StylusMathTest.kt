package com.ultradisplay.app

import com.ultradisplay.app.input.StylusMath
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI

class StylusMathTest {
    @Test
    fun zeroTiltGivesZeroCartesianAngles() {
        val (tx, ty) = StylusMath.convertTiltToWindows(0f, 0f)
        assertEquals(0, tx)
        assertEquals(0, ty)
    }

    @Test
    fun tilt45DegreesAcrossAllFourQuadrants() {
        val tilt = (PI / 4.0).toFloat()
        // Orientation 0 -> tilted away/up => tiltY negative
        val (tx0, ty0) = StylusMath.convertTiltToWindows(tilt, 0f)
        assertEquals(0, tx0)
        assertEquals(-45, ty0)

        // Orientation +PI/2 -> tilted right => tiltX positive
        val (tx1, ty1) = StylusMath.convertTiltToWindows(tilt, (PI / 2.0).toFloat())
        assertEquals(45, tx1)
        assertEquals(0, ty1)

        // Orientation PI -> tilted toward user => tiltY positive
        val (tx2, ty2) = StylusMath.convertTiltToWindows(tilt, PI.toFloat())
        assertEquals(0, tx2)
        assertEquals(45, ty2)

        // Orientation -PI/2 -> tilted left => tiltX negative
        val (tx3, ty3) = StylusMath.convertTiltToWindows(tilt, (-PI / 2.0).toFloat())
        assertEquals(-45, tx3)
        assertEquals(0, ty3)
    }

    @Test
    fun extremeTiltClampsWithoutNaN() {
        val (tx, ty) = StylusMath.convertTiltToWindows((PI / 2.0).toFloat(), (PI / 4.0).toFloat())
        assertTrue(tx in -90..90)
        assertTrue(ty in -90..90)
    }

    @Test
    fun pressureCurvesShapeMonotonically() {
        val soft = StylusMath.mapPressure(0.5f, StylusMath.PressureCurve.SOFT)
        val lin = StylusMath.mapPressure(0.5f, StylusMath.PressureCurve.LINEAR)
        val firm = StylusMath.mapPressure(0.5f, StylusMath.PressureCurve.FIRM)
        assertTrue(soft > lin)
        assertTrue(lin > firm)
        assertEquals(512, lin)
        assertEquals(1024, StylusMath.mapPressure(1.0f, StylusMath.PressureCurve.FIRM))
    }

    @Test
    fun viewToNormalizedHandlesLetterboxAndZoom() {
        // 16:9 (1920x1080) inside 16:10 (1600x1000) -> drawW=1600, drawH=900, offY=50
        val (cx, cy) = StylusMath.mapViewToNormalized(800f, 500f, 1600, 1000, 1920, 1080)
        assertTrue(cx in 32760..32775)
        assertTrue(cy in 32760..32775)

        // Top edge of letterboxed video at y=50 maps to 0
        val (lx, ty) = StylusMath.mapViewToNormalized(0f, 50f, 1600, 1000, 1920, 1080)
        assertEquals(0, lx)
        assertEquals(0, ty)

        // With 2x zoom centered and panX=0, xPx=1200 (25% right of center) maps to 12.5% right of center = ~0.625
        val (zx, _) = StylusMath.mapViewToNormalized(1200f, 500f, 1600, 1000, 1920, 1080, zoom = 2f)
        assertTrue(zx in 40900..41000)
    }

    @Test
    fun fitInsideLetterboxesToStreamAspect() {
        // 16:9 stream on a 16:10 tablet -> bars top/bottom, same rect mapViewToNormalized assumes.
        assertEquals(2560 to 1440, StylusMath.fitInside(2560, 1600, 1920, 1080))
        // Exact aspect fills the view.
        assertEquals(2560 to 1600, StylusMath.fitInside(2560, 1600, 2560, 1600))
        // Narrower stream -> bars left/right.
        assertEquals(1200 to 1600, StylusMath.fitInside(2560, 1600, 1440, 1920))
    }

    @Test
    fun smartPalmRejectionLetsFingersThroughAfterPenLifts() {
        // Never used the pen: fingers always pass.
        assertFalse(StylusMath.smartRejectsFinger(penInRange = false, nowMs = 10_000, lastPenEventMs = 0))
        // Pen just lifted (out of range): blocked briefly, then fingers pass.
        assertTrue(StylusMath.smartRejectsFinger(penInRange = false, nowMs = 1_100, lastPenEventMs = 1_000))
        assertFalse(StylusMath.smartRejectsFinger(penInRange = false, nowMs = 1_200, lastPenEventMs = 1_000))
        // Pen hovering: fingers blocked.
        assertTrue(StylusMath.smartRejectsFinger(penInRange = true, nowMs = 1_400, lastPenEventMs = 1_000))
        // Hover exit never arrived: the stale "in range" expires.
        assertFalse(StylusMath.smartRejectsFinger(penInRange = true, nowMs = 1_600, lastPenEventMs = 1_000))
    }
}
