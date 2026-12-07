package com.ultradisplay.app.ui

import android.animation.ObjectAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import kotlin.math.hypot
import kotlin.math.roundToInt

/**
 * The floating stream button: a dark translucent rounded square with three light rings.
 * Drag it anywhere (the activity snaps it to the nearest side), tap it to open the menu.
 * It fades to 40% after 3 s untouched.
 *
 * A plain View rather than Compose on purpose: it always claims ACTION_DOWN inside its bounds,
 * so a touch on the button never leaks through to the PC, and drags use screen (raw)
 * coordinates, which don't shift while the view itself moves.
 */
@SuppressLint("ViewConstructor")
class AssistiveFloatingView(
    context: Context,
    private val actions: AssistiveActions,
) : View(context) {
    private val density = resources.displayMetrics.density
    private val sizePx = (60 * density).roundToInt()
    private val corner = 18 * density
    private val touchSlop = ViewConfiguration.get(context).scaledTouchSlop

    private val fill = paint(Color.argb(184, 0x1C, 0x1C, 0x1E)) // #1C1C1E at 72%
    private val outerRing = paint(Color.argb(46, 255, 255, 255))
    private val middleRing = paint(Color.argb(82, 255, 255, 255))
    private val innerDot = paint(Color.argb(235, 255, 255, 255))

    private var downRawX = 0f
    private var downRawY = 0f
    private var lastRawX = 0f
    private var lastRawY = 0f
    private var dragging = false
    private var fadeAnim: ObjectAnimator? = null
    private val fadeOut = Runnable { animateAlpha(IDLE_ALPHA) }

    init {
        contentDescription = "Ultra Display menu. Drag to move."
        isClickable = true
        isFocusable = false
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_YES
    }

    private fun paint(color: Int) = Paint(Paint.ANTI_ALIAS_FLAG).apply { this.color = color }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        setMeasuredDimension(sizePx, sizePx)
    }

    override fun onDraw(canvas: Canvas) {
        val w = width.toFloat()
        val h = height.toFloat()
        canvas.drawRoundRect(0f, 0f, w, h, corner, corner, fill)
        val cx = w / 2f
        val cy = h / 2f
        canvas.drawCircle(cx, cy, 21 * density, outerRing)
        canvas.drawCircle(cx, cy, 16 * density, middleRing)
        canvas.drawCircle(cx, cy, 11 * density, innerDot)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                wake()
                downRawX = event.rawX
                downRawY = event.rawY
                lastRawX = downRawX
                lastRawY = downRawY
                dragging = false
            }
            MotionEvent.ACTION_MOVE -> {
                val x = event.rawX
                val y = event.rawY
                if (dragging) {
                    actions.onDrag(x - lastRawX, y - lastRawY)
                } else if (hypot(x - downRawX, y - downRawY) > touchSlop) {
                    dragging = true
                    actions.onDrag(x - downRawX, y - downRawY)
                }
                lastRawX = x
                lastRawY = y
            }
            MotionEvent.ACTION_UP -> {
                if (dragging) actions.onDragEnd() else performClick()
                dragging = false
                scheduleFade()
            }
            MotionEvent.ACTION_CANCEL -> {
                if (dragging) actions.onDragEnd()
                dragging = false
                scheduleFade()
            }
        }
        return true
    }

    override fun performClick(): Boolean {
        super.performClick()
        actions.onMenuOpenChanged(true)
        return true
    }

    override fun onVisibilityChanged(changedView: View, visibility: Int) {
        super.onVisibilityChanged(changedView, visibility)
        if (visibility == VISIBLE && isShown) {
            wake()
            scheduleFade()
        }
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        scheduleFade()
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(fadeOut)
        fadeAnim?.cancel()
        super.onDetachedFromWindow()
    }

    private fun wake() {
        removeCallbacks(fadeOut)
        animateAlpha(1f)
    }

    private fun scheduleFade() {
        removeCallbacks(fadeOut)
        postDelayed(fadeOut, IDLE_FADE_MS)
    }

    // Separate from animate(): the activity uses the view's ViewPropertyAnimator to slide it to
    // an edge and cancels it while dragging, which must not freeze the fade.
    private fun animateAlpha(target: Float) {
        fadeAnim?.cancel()
        fadeAnim = ObjectAnimator.ofFloat(this, ALPHA, alpha, target).apply {
            duration = 350
            start()
        }
    }

    private companion object {
        const val IDLE_FADE_MS = 3_000L
        const val IDLE_ALPHA = 0.4f
    }
}
