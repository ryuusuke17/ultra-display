package com.ultradisplay.app.ui

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.util.SparseArray
import android.view.View
import com.ultradisplay.app.protocol.UltraProtocol

/**
 * Hardware-cursor + 0 ms local stylus/pointer hover-ring overlay rendered directly above SurfaceView.
 */
class CursorOverlayView(context: Context) : View(context) {
    private data class CachedCursor(
        val bitmap: Bitmap,
        val hotspotX: Int,
        val hotspotY: Int
    )

    private val shapeCache = SparseArray<CachedCursor>()
    private var enabledOverlay = true

    private var remoteVisible = false
    private var remoteNormX = 0
    private var remoteNormY = 0
    private var remoteShapeId = 0

    private var localActive = false
    private var localX = 0f
    private var localY = 0f

    private val bitmapPaint = Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG)
    private val localRingPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(210, 82, 224, 255)
        style = Paint.Style.STROKE
        strokeWidth = 3.5f
    }
    private val localDotPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.argb(230, 255, 255, 255)
        style = Paint.Style.FILL
    }
    private val fallbackFillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.WHITE
        style = Paint.Style.FILL
    }
    private val fallbackStrokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.BLACK
        style = Paint.Style.STROKE
        strokeWidth = 2.5f
    }
    private val arrowPath = Path()
    private val dstRect = RectF()

    fun setOverlayEnabled(enabled: Boolean) {
        enabledOverlay = enabled
        postInvalidate()
    }

    fun updateRemoteShape(shape: UltraProtocol.CursorShape) {
        val pxCount = shape.width * shape.height
        val argb = IntArray(pxCount)
        val src = shape.rgba
        for (i in 0 until pxCount) {
            val o = i * 4
            val r = src[o].toInt() and 0xFF
            val g = src[o + 1].toInt() and 0xFF
            val b = src[o + 2].toInt() and 0xFF
            val a = src[o + 3].toInt() and 0xFF
            argb[i] = (a shl 24) or (r shl 16) or (g shl 8) or b
        }
        val bmp = Bitmap.createBitmap(argb, shape.width, shape.height, Bitmap.Config.ARGB_8888)
        synchronized(shapeCache) {
            shapeCache.put(shape.shapeId, CachedCursor(bmp, shape.hotspotX, shape.hotspotY))
        }
        postInvalidate()
    }

    fun updateRemoteCursor(pos: UltraProtocol.CursorPos) {
        remoteVisible = pos.visible
        remoteNormX = pos.normX
        remoteNormY = pos.normY
        if (pos.shapeId != 0) {
            remoteShapeId = pos.shapeId
        }
        postInvalidate()
    }

    fun updateLocalPointer(xPx: Float, yPx: Float, active: Boolean) {
        localActive = active
        localX = xPx
        localY = yPx
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        if (!enabledOverlay) return

        if (remoteVisible && width > 0 && height > 0) {
            val rx = (remoteNormX / 65535f) * width
            val ry = (remoteNormY / 65535f) * height
            val cached = synchronized(shapeCache) { shapeCache.get(remoteShapeId) }
            if (cached != null) {
                val scale = (resources.displayMetrics.density * 0.75f).coerceIn(1f, 2f)
                val left = rx - cached.hotspotX * scale
                val top = ry - cached.hotspotY * scale
                dstRect.set(
                    left,
                    top,
                    left + cached.bitmap.width * scale,
                    top + cached.bitmap.height * scale
                )
                canvas.drawBitmap(cached.bitmap, null, dstRect, bitmapPaint)
            } else {
                drawFallbackArrow(canvas, rx, ry)
            }
        }

        if (localActive) {
            val radius = resources.displayMetrics.density * 10f
            canvas.drawCircle(localX, localY, radius, localRingPaint)
            canvas.drawCircle(localX, localY, 3f, localDotPaint)
        }
    }

    private fun drawFallbackArrow(canvas: Canvas, x: Float, y: Float) {
        val s = resources.displayMetrics.density * 11f
        arrowPath.reset()
        arrowPath.moveTo(x, y)
        arrowPath.lineTo(x, y + s * 1.35f)
        arrowPath.lineTo(x + s * 0.35f, y + s * 1.02f)
        arrowPath.lineTo(x + s * 0.62f, y + s * 1.52f)
        arrowPath.lineTo(x + s * 0.82f, y + s * 1.40f)
        arrowPath.lineTo(x + s * 0.56f, y + s * 0.92f)
        arrowPath.lineTo(x + s * 0.98f, y + s * 0.92f)
        arrowPath.close()
        canvas.drawPath(arrowPath, fallbackFillPaint)
        canvas.drawPath(arrowPath, fallbackStrokePaint)
    }
}
