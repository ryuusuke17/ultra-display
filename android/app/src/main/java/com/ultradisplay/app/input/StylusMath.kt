package com.ultradisplay.app.input

import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.roundToInt
import kotlin.math.sin

object StylusMath {
    enum class PressureCurve {
        SOFT,
        LINEAR,
        FIRM
    }

    /**
     * Exact singularity-safe projection from Android polar (AXIS_TILT, AXIS_ORIENTATION) in radians
     * to Windows POINTER_PEN_INFO Cartesian (tiltX, tiltY) in [-90, 90] degrees.
     */
    fun convertTiltToWindows(tiltRad: Float, orientationRad: Float): Pair<Int, Int> {
        val clampedTilt = tiltRad.toDouble().coerceIn(0.0, Math.PI / 2.0)
        val sinT = sin(clampedTilt)
        val cosT = cos(clampedTilt).coerceAtLeast(1e-6)
        val orient = orientationRad.toDouble()

        val tx = Math.toDegrees(atan2(sinT * sin(orient), cosT)).roundToInt().coerceIn(-90, 90)
        val ty = Math.toDegrees(atan2(-sinT * cos(orient), cosT)).roundToInt().coerceIn(-90, 90)
        return tx to ty
    }

    fun mapPressure(rawPressure: Float, curve: PressureCurve = PressureCurve.LINEAR): Int {
        val p = rawPressure.coerceIn(0f, 1f).toDouble()
        val shaped = when (curve) {
            PressureCurve.SOFT -> Math.pow(p, 0.72)
            PressureCurve.LINEAR -> p
            PressureCurve.FIRM -> Math.pow(p, 1.35)
        }
        return (shaped * 1024.0).roundToInt().coerceIn(0, 1024)
    }

    /**
     * Maps view pixel coordinates (xPx, yPx) onto normalized Windows monitor space (0..65535),
     * compensating for aspect-ratio letterboxing AND local zoom/pan transformations.
     */
    fun mapViewToNormalized(
        xPx: Float,
        yPx: Float,
        viewW: Int,
        viewH: Int,
        streamW: Int,
        streamH: Int,
        zoom: Float = 1f,
        panX: Float = 0f,
        panY: Float = 0f
    ): Pair<Int, Int> {
        if (viewW <= 0 || viewH <= 0 || streamW <= 0 || streamH <= 0) {
            return 0 to 0
        }
        val z = zoom.coerceAtLeast(1f)
        // Undo container scale/translation centered at view midpoint
        val cx = viewW / 2f
        val cy = viewH / 2f
        val unzoomedX = (xPx - cx - panX) / z + cx
        val unzoomedY = (yPx - cy - panY) / z + cy

        // Fit stream aspect ratio inside viewW x viewH
        val viewAspect = viewW.toFloat() / viewH.toFloat()
        val streamAspect = streamW.toFloat() / streamH.toFloat()
        val drawW: Float
        val drawH: Float
        val offX: Float
        val offY: Float
        if (streamAspect > viewAspect) {
            drawW = viewW.toFloat()
            drawH = viewW.toFloat() / streamAspect
            offX = 0f
            offY = (viewH - drawH) / 2f
        } else {
            drawH = viewH.toFloat()
            drawW = viewH.toFloat() * streamAspect
            offX = (viewW - drawW) / 2f
            offY = 0f
        }

        val u = ((unzoomedX - offX) / drawW.coerceAtLeast(1f)).coerceIn(0f, 1f)
        val v = ((unzoomedY - offY) / drawH.coerceAtLeast(1f)).coerceIn(0f, 1f)
        return (u * 65535f).roundToInt().coerceIn(0, 65535) to
            (v * 65535f).roundToInt().coerceIn(0, 65535)
    }

    /** Largest `streamW:streamH` rectangle that fits in `viewW x viewH` (same fit as above). */
    fun fitInside(viewW: Int, viewH: Int, streamW: Int, streamH: Int): Pair<Int, Int> {
        if (viewW <= 0 || viewH <= 0 || streamW <= 0 || streamH <= 0) return viewW to viewH
        val streamAspect = streamW.toFloat() / streamH.toFloat()
        return if (streamAspect > viewW.toFloat() / viewH.toFloat()) {
            viewW to (viewW / streamAspect).roundToInt().coerceIn(1, viewH)
        } else {
            (viewH * streamAspect).roundToInt().coerceIn(1, viewW) to viewH
        }
    }

    /** Fingers are ignored this long after the pen's last event (lift, hover, move). */
    const val PALM_GRACE_MS = 150L

    /** A pen "in range" with no event for this long is treated as gone (missed hover exit). */
    const val PEN_RANGE_TIMEOUT_MS = 500L

    /**
     * Smart palm rejection: ignore fingers only while the pen is near the screen.
     * `penInRange` is set by pen hover/contact and cleared by lift, hover exit and cancel; it is
     * trusted for at most [PEN_RANGE_TIMEOUT_MS] so a missed hover exit can't block fingers.
     */
    fun smartRejectsFinger(penInRange: Boolean, nowMs: Long, lastPenEventMs: Long): Boolean {
        if (lastPenEventMs <= 0L) return false
        val sincePen = nowMs - lastPenEventMs
        return sincePen < PALM_GRACE_MS || (penInRange && sincePen < PEN_RANGE_TIMEOUT_MS)
    }
}
