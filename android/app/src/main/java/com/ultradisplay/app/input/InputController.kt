package com.ultradisplay.app.input

import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import com.ultradisplay.app.protocol.UltraProtocol
import kotlin.math.hypot
import kotlin.math.roundToInt

class InputController(
    var pressureCurve: StylusMath.PressureCurve = StylusMath.PressureCurve.LINEAR,
    var palmRejection: PalmRejectionMode = PalmRejectionMode.SMART,
    var sideButtonAction: SideButtonAction = SideButtonAction.BARREL,
    var touchMode: TouchInputMode = TouchInputMode.DIRECT,
    private val sendPen: (UltraProtocol.PenInput) -> Unit,
    private val sendTouch: (UltraProtocol.TouchInput) -> Unit,
    private val sendRelative: (UltraProtocol.RelativeInput) -> Unit,
    private val onLocalCursor: (xPx: Float, yPx: Float, active: Boolean) -> Unit,
    private val onViewportChanged: (zoom: Float, panX: Float, panY: Float) -> Unit
) {
    enum class PalmRejectionMode {
        SMART,
        STYLUS_ONLY,
        OFF
    }

    enum class SideButtonAction {
        BARREL,
        HOLD_TO_ERASE,
        RIGHT_CLICK,
        UNDO
    }

    enum class TouchInputMode(val label: String) {
        DIRECT("Direct"),
        TRACKPAD("Trackpad"),
        LOCAL_ZOOM("Zoom")
    }

    var streamWidth: Int = 1920
    var streamHeight: Int = 1080
    var zoom: Float = 1f
        private set
    var panX: Float = 0f
        private set
    var panY: Float = 0f
        private set

    private var stylusInRange = false
    private var lastStylusActivityMs = 0L
    private var prevSidePressed = false

    // Trackpad gesture state
    private var trackpadDownMs = 0L
    private var trackpadMovedPx = 0f
    private var trackpadLastX = 0f
    private var trackpadLastY = 0f
    private var trackpadMaxPointers = 0

    // Local zoom gesture state
    private var zoomLastDist = 0f
    private var zoomLastMidX = 0f
    private var zoomLastMidY = 0f

    fun resetZoom() {
        zoom = 1f
        panX = 0f
        panY = 0f
        onViewportChanged(zoom, panX, panY)
    }

    fun onHoverEvent(view: View, event: MotionEvent): Boolean {
        val idx = event.actionIndex
        if (!isStylusTool(event.getToolType(idx))) return false
        dispatchStylusEvent(view, event, isHover = true)
        return true
    }

    fun onTouchEvent(view: View, event: MotionEvent): Boolean {
        val idx = event.actionIndex
        val tool = event.getToolType(idx)

        if (isStylusTool(tool)) {
            if (event.actionMasked == MotionEvent.ACTION_DOWN) {
                view.rootView?.requestUnbufferedDispatch(event)
            }
            dispatchStylusEvent(view, event, isHover = false)
            return true
        }

        // Finger / multi-touch handling
        if (isPalmRejected()) {
            return true
        }

        return when (touchMode) {
            TouchInputMode.DIRECT -> handleDirectTouch(view, event)
            TouchInputMode.TRACKPAD -> handleTrackpadTouch(view, event)
            TouchInputMode.LOCAL_ZOOM -> handleLocalZoomTouch(view, event)
        }
    }

    private fun isStylusTool(toolType: Int): Boolean {
        return toolType == MotionEvent.TOOL_TYPE_STYLUS || toolType == MotionEvent.TOOL_TYPE_ERASER
    }

    /** Some touch panels report fingers as TOOL_TYPE_UNKNOWN; treat those as fingers too. */
    private fun isFingerTool(toolType: Int): Boolean {
        return toolType == MotionEvent.TOOL_TYPE_FINGER || toolType == MotionEvent.TOOL_TYPE_UNKNOWN
    }

    private fun isPalmRejected(): Boolean {
        return when (palmRejection) {
            PalmRejectionMode.OFF -> false
            PalmRejectionMode.STYLUS_ONLY -> true
            PalmRejectionMode.SMART ->
                StylusMath.smartRejectsFinger(stylusInRange, SystemClock.uptimeMillis(), lastStylusActivityMs)
        }
    }

    private fun dispatchStylusEvent(view: View, event: MotionEvent, isHover: Boolean) {
        val ptrIdx = 0
        if (ptrIdx >= event.pointerCount) return

        lastStylusActivityMs = SystemClock.uptimeMillis()
        val action = event.actionMasked
        val tool = event.getToolType(ptrIdx)

        val btnState = event.buttonState
        val sidePressed =
            (btnState and MotionEvent.BUTTON_STYLUS_PRIMARY) != 0 ||
                (btnState and MotionEvent.BUTTON_STYLUS_SECONDARY) != 0
        val sideRising = sidePressed && !prevSidePressed
        prevSidePressed = sidePressed

        if (sideRising) {
            when (sideButtonAction) {
                SideButtonAction.RIGHT_CLICK -> {
                    sendRelative(
                        UltraProtocol.RelativeInput(
                            kind = UltraProtocol.REL_KIND_MOUSE,
                            buttonsOrMods = UltraProtocol.MOUSE_RIGHT_DOWN or UltraProtocol.MOUSE_RIGHT_UP,
                            dxOrVk = 0
                        )
                    )
                }
                SideButtonAction.UNDO -> {
                    sendRelative(
                        UltraProtocol.RelativeInput(
                            kind = UltraProtocol.REL_KIND_KEY_CHORD,
                            buttonsOrMods = UltraProtocol.MOD_CTRL,
                            dxOrVk = 0x5A // 'Z'
                        )
                    )
                }
                else -> {}
            }
        }

        var baseFlags = 0
        val isEraser = tool == MotionEvent.TOOL_TYPE_ERASER ||
            (sidePressed && sideButtonAction == SideButtonAction.HOLD_TO_ERASE)
        if (isEraser) {
            baseFlags = baseFlags or UltraProtocol.PEN_FLAG_ERASER or UltraProtocol.PEN_FLAG_INVERTED
        }
        if (sidePressed && sideButtonAction == SideButtonAction.BARREL) {
            baseFlags = baseFlags or UltraProtocol.PEN_FLAG_BARREL1
        }

        val hasTilt = event.device?.getMotionRange(MotionEvent.AXIS_TILT, event.source) != null

        // Drain historical high-polling-rate points first so 240Hz+ strokes are lossless.
        if (action == MotionEvent.ACTION_MOVE || action == MotionEvent.ACTION_HOVER_MOVE) {
            val hist = event.historySize
            for (h in 0 until hist) {
                val hx = event.getHistoricalX(ptrIdx, h)
                val hy = event.getHistoricalY(ptrIdx, h)
                val hp = event.getHistoricalPressure(ptrIdx, h)
                val ht = if (hasTilt) event.getHistoricalAxisValue(MotionEvent.AXIS_TILT, ptrIdx, h) else 0f
                val ho = if (hasTilt) event.getHistoricalAxisValue(MotionEvent.AXIS_ORIENTATION, ptrIdx, h) else 0f
                val flags = baseFlags or if (isHover) {
                    UltraProtocol.PEN_FLAG_INRANGE
                } else {
                    UltraProtocol.PEN_FLAG_INRANGE or UltraProtocol.PEN_FLAG_INCONTACT
                }
                emitPenSample(view, hx, hy, hp, ht, ho, flags, isHover, event.getHistoricalEventTime(h))
            }
        }

        val curFlags = when (action) {
            MotionEvent.ACTION_HOVER_ENTER, MotionEvent.ACTION_HOVER_MOVE -> {
                stylusInRange = true
                baseFlags or UltraProtocol.PEN_FLAG_INRANGE
            }
            MotionEvent.ACTION_HOVER_EXIT -> {
                stylusInRange = false
                baseFlags
            }
            MotionEvent.ACTION_DOWN -> {
                stylusInRange = true
                baseFlags or UltraProtocol.PEN_FLAG_INRANGE or UltraProtocol.PEN_FLAG_INCONTACT or UltraProtocol.PEN_FLAG_DOWN
            }
            MotionEvent.ACTION_MOVE -> {
                stylusInRange = true
                baseFlags or UltraProtocol.PEN_FLAG_INRANGE or UltraProtocol.PEN_FLAG_INCONTACT
            }
            MotionEvent.ACTION_UP -> {
                // Lifted: hover events (if the pen supports them) set this again while it stays near.
                stylusInRange = false
                baseFlags or UltraProtocol.PEN_FLAG_INRANGE or UltraProtocol.PEN_FLAG_UP
            }
            MotionEvent.ACTION_CANCEL -> {
                stylusInRange = false
                baseFlags or UltraProtocol.PEN_FLAG_CANCEL
            }
            else -> baseFlags
        }

        val curTilt = if (hasTilt) event.getAxisValue(MotionEvent.AXIS_TILT, ptrIdx) else 0f
        val curOrient = if (hasTilt) event.getAxisValue(MotionEvent.AXIS_ORIENTATION, ptrIdx) else 0f
        val curX = event.getX(ptrIdx)
        val curY = event.getY(ptrIdx)
        val localActive = action != MotionEvent.ACTION_HOVER_EXIT && action != MotionEvent.ACTION_CANCEL
        onLocalCursor(curX, curY, localActive)

        emitPenSample(
            view = view,
            xPx = curX,
            yPx = curY,
            rawPressure = if (isHover) 0f else event.getPressure(ptrIdx),
            tiltRad = curTilt,
            orientRad = curOrient,
            flags = curFlags,
            isHover = isHover,
            eventTimeMs = event.eventTime
        )
    }

    private fun emitPenSample(
        view: View,
        xPx: Float,
        yPx: Float,
        rawPressure: Float,
        tiltRad: Float,
        orientRad: Float,
        flags: Int,
        isHover: Boolean,
        eventTimeMs: Long
    ) {
        val (nx, ny) = StylusMath.mapViewToNormalized(
            xPx,
            yPx,
            view.width,
            view.height,
            streamWidth,
            streamHeight,
            zoom,
            panX,
            panY
        )
        val (tx, ty) = StylusMath.convertTiltToWindows(tiltRad, orientRad)
        val pressure = if (isHover || (flags and UltraProtocol.PEN_FLAG_INCONTACT) == 0) {
            0
        } else {
            StylusMath.mapPressure(rawPressure, pressureCurve)
        }
        sendPen(
            UltraProtocol.PenInput(
                penFlags = flags,
                normX = nx,
                normY = ny,
                pressure = pressure,
                tiltX = tx,
                tiltY = ty,
                clientEventUs = (eventTimeMs * 1000L) and 0xFFFFFFFFL
            )
        )
    }

    private fun handleDirectTouch(view: View, event: MotionEvent): Boolean {
        val action = event.actionMasked
        if (action == MotionEvent.ACTION_DOWN) {
            view.rootView?.requestUnbufferedDispatch(event)
        }
        val actionIdx = event.actionIndex
        val list = ArrayList<UltraProtocol.TouchContact>(minOf(event.pointerCount, 10))
        for (i in 0 until minOf(event.pointerCount, 10)) {
            if (!isFingerTool(event.getToolType(i))) continue
            val state = when {
                action == MotionEvent.ACTION_CANCEL -> UltraProtocol.TOUCH_STATE_CANCEL
                (action == MotionEvent.ACTION_DOWN || action == MotionEvent.ACTION_POINTER_DOWN) && i == actionIdx ->
                    UltraProtocol.TOUCH_STATE_DOWN
                (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP) && i == actionIdx ->
                    UltraProtocol.TOUCH_STATE_UP
                else -> UltraProtocol.TOUCH_STATE_MOVE
            }
            val (nx, ny) = StylusMath.mapViewToNormalized(
                event.getX(i),
                event.getY(i),
                view.width,
                view.height,
                streamWidth,
                streamHeight,
                zoom,
                panX,
                panY
            )
            list.add(
                UltraProtocol.TouchContact(
                    contactId = event.getPointerId(i),
                    state = state,
                    normX = nx,
                    normY = ny
                )
            )
        }
        if (list.isNotEmpty()) {
            sendTouch(UltraProtocol.TouchInput(list))
        }
        return true
    }

    private fun handleTrackpadTouch(view: View, event: MotionEvent): Boolean {
        val density = view.resources.displayMetrics.density.coerceAtLeast(1f)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                trackpadDownMs = event.eventTime
                trackpadMovedPx = 0f
                trackpadMaxPointers = 1
                trackpadLastX = event.x
                trackpadLastY = event.y
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                trackpadMaxPointers = maxOf(trackpadMaxPointers, event.pointerCount)
                trackpadLastX = averageX(event)
                trackpadLastY = averageY(event)
            }
            MotionEvent.ACTION_MOVE -> {
                val cx = averageX(event)
                val cy = averageY(event)
                val dxPx = cx - trackpadLastX
                val dyPx = cy - trackpadLastY
                trackpadMovedPx += hypot(dxPx, dyPx)
                trackpadLastX = cx
                trackpadLastY = cy

                if (event.pointerCount >= 2) {
                    val wy = (dyPx * 1.5f).roundToInt()
                    val wx = (-dxPx * 1.5f).roundToInt()
                    if (wy != 0 || wx != 0) {
                        sendRelative(
                            UltraProtocol.RelativeInput(
                                kind = UltraProtocol.REL_KIND_MOUSE,
                                buttonsOrMods = 0,
                                dxOrVk = 0,
                                dy = 0,
                                wheelY = wy,
                                wheelX = wx
                            )
                        )
                    }
                } else {
                    val gain = 1.6f / density
                    val dx = (dxPx * gain * 1.5f).roundToInt()
                    val dy = (dyPx * gain * 1.5f).roundToInt()
                    if (dx != 0 || dy != 0) {
                        sendRelative(
                            UltraProtocol.RelativeInput(
                                kind = UltraProtocol.REL_KIND_MOUSE,
                                buttonsOrMods = 0,
                                dxOrVk = dx,
                                dy = dy
                            )
                        )
                    }
                }
            }
            MotionEvent.ACTION_UP -> {
                val dur = event.eventTime - trackpadDownMs
                if (dur < 240L && trackpadMovedPx < 18f * density) {
                    val btnFlags = if (trackpadMaxPointers >= 2) {
                        UltraProtocol.MOUSE_RIGHT_DOWN or UltraProtocol.MOUSE_RIGHT_UP
                    } else {
                        UltraProtocol.MOUSE_LEFT_DOWN or UltraProtocol.MOUSE_LEFT_UP
                    }
                    sendRelative(
                        UltraProtocol.RelativeInput(
                            kind = UltraProtocol.REL_KIND_MOUSE,
                            buttonsOrMods = btnFlags,
                            dxOrVk = 0
                        )
                    )
                }
            }
        }
        return true
    }

    private fun handleLocalZoomTouch(view: View, event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                zoomLastMidX = event.x
                zoomLastMidY = event.y
                zoomLastDist = 0f
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                if (event.pointerCount >= 2) {
                    zoomLastDist = pointerSpan(event)
                    zoomLastMidX = averageX(event)
                    zoomLastMidY = averageY(event)
                }
            }
            MotionEvent.ACTION_MOVE -> {
                val midX = averageX(event)
                val midY = averageY(event)
                if (event.pointerCount >= 2) {
                    val span = pointerSpan(event)
                    if (zoomLastDist > 10f && span > 10f) {
                        val factor = span / zoomLastDist
                        zoom = (zoom * factor).coerceIn(1f, 4f)
                    }
                    zoomLastDist = span
                }
                if (zoom > 1.01f) {
                    panX += midX - zoomLastMidX
                    panY += midY - zoomLastMidY
                    val maxPanX = (view.width * (zoom - 1f)) / 2f
                    val maxPanY = (view.height * (zoom - 1f)) / 2f
                    panX = panX.coerceIn(-maxPanX, maxPanX)
                    panY = panY.coerceIn(-maxPanY, maxPanY)
                } else {
                    zoom = 1f
                    panX = 0f
                    panY = 0f
                }
                zoomLastMidX = midX
                zoomLastMidY = midY
                onViewportChanged(zoom, panX, panY)
            }
        }
        return true
    }

    private fun averageX(event: MotionEvent): Float {
        var sum = 0f
        for (i in 0 until event.pointerCount) sum += event.getX(i)
        return sum / event.pointerCount.coerceAtLeast(1)
    }

    private fun averageY(event: MotionEvent): Float {
        var sum = 0f
        for (i in 0 until event.pointerCount) sum += event.getY(i)
        return sum / event.pointerCount.coerceAtLeast(1)
    }

    private fun pointerSpan(event: MotionEvent): Float {
        if (event.pointerCount < 2) return 0f
        return hypot(event.getX(1) - event.getX(0), event.getY(1) - event.getY(0))
    }
}
