package com.ultradisplay.app.ui

import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import com.ultradisplay.app.input.InputController
import com.ultradisplay.app.input.StylusMath
import com.ultradisplay.app.protocol.UltraProtocol
import com.ultradisplay.app.transport.PairedHostStore
import com.ultradisplay.app.transport.SavedHost
import com.ultradisplay.app.transport.StreamClient
import com.ultradisplay.app.transport.isExtendErrorCode
import com.ultradisplay.app.video.LowLatencyDecoder

class StreamActivity : ComponentActivity(), SurfaceHolder.Callback {
    companion object {
        const val EXTRA_SUPPRESS_AUTO_CONNECT = "suppressAutoConnect"
    }

    private lateinit var viewportContainer: FrameLayout
    private lateinit var surfaceView: SurfaceView
    private lateinit var cursorOverlay: CursorOverlayView
    private lateinit var hudView: TextView
    private lateinit var errorCard: LinearLayout
    private lateinit var errorMsgView: TextView
    private lateinit var errorPrimaryBtn: Button
    private lateinit var modeBtn: Button
    private lateinit var resetZoomBtn: Button
    private lateinit var inputController: InputController

    @Volatile
    private var decoder: LowLatencyDecoder? = null
    @Volatile
    private var client: StreamClient? = null
    private var activeHolder: SurfaceHolder? = null
    private var currentDisplayMode: String = "mirror"
    private var currentIsHevc: Boolean = false
    private var streamWidth: Int = 1920
    private var streamHeight: Int = 1080
    private var showHud: Boolean = true
    private var cursorOverlayEnabled: Boolean = true
    private var pillExpanded: Boolean = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        requestHighestRefreshRate()

        showHud = intent.getBooleanExtra("showHud", true)
        cursorOverlayEnabled = intent.getBooleanExtra("hardwareCursor", true)

        val curve = runCatching {
            StylusMath.PressureCurve.valueOf(intent.getStringExtra("pressureCurve") ?: "LINEAR")
        }.getOrDefault(StylusMath.PressureCurve.LINEAR)
        val palm = runCatching {
            InputController.PalmRejectionMode.valueOf(intent.getStringExtra("palmRejection") ?: "SMART")
        }.getOrDefault(InputController.PalmRejectionMode.SMART)
        val sideBtn = runCatching {
            InputController.SideButtonAction.valueOf(intent.getStringExtra("sideButton") ?: "BARREL")
        }.getOrDefault(InputController.SideButtonAction.BARREL)
        val touchMode = runCatching {
            InputController.TouchInputMode.valueOf(intent.getStringExtra("touchMode") ?: "DIRECT")
        }.getOrDefault(InputController.TouchInputMode.DIRECT)

        inputController = InputController(
            pressureCurve = curve,
            palmRejection = palm,
            sideButtonAction = sideBtn,
            touchMode = touchMode,
            sendPen = { pen -> client?.sendPenInput(pen) },
            sendTouch = { touch -> client?.sendTouchInput(touch) },
            sendRelative = { rel -> client?.sendRelativeInput(rel) },
            onLocalCursor = { x, y, active ->
                if (cursorOverlayEnabled) {
                    cursorOverlay.updateLocalPointer(x, y, active)
                }
            },
            onViewportChanged = { zoom, panX, panY ->
                viewportContainer.scaleX = zoom
                viewportContainer.scaleY = zoom
                viewportContainer.translationX = panX
                viewportContainer.translationY = panY
                if (::resetZoomBtn.isInitialized) {
                    resetZoomBtn.visibility = if (zoom > 1.05f) View.VISIBLE else View.GONE
                }
            }
        )

        val root = FrameLayout(this).apply {
            setBackgroundColor(Color.BLACK)
            setOnHoverListener { v, ev -> inputController.onHoverEvent(v, ev) }
            setOnTouchListener { v, ev -> inputController.onTouchEvent(v, ev) }
        }

        viewportContainer = FrameLayout(this)
        surfaceView = SurfaceView(this).apply {
            holder.addCallback(this@StreamActivity)
        }
        cursorOverlay = CursorOverlayView(this).apply {
            setOverlayEnabled(cursorOverlayEnabled)
        }
        viewportContainer.addView(
            surfaceView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )
        viewportContainer.addView(
            cursorOverlay,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )

        hudView = TextView(this).apply {
            setTextColor(Color.WHITE)
            setBackgroundColor(0x99000000.toInt())
            textSize = 12f
            setPadding(20, 10, 20, 10)
            text = "Connecting..."
            visibility = if (showHud) View.VISIBLE else View.GONE
        }

        val edgePill = buildEdgePill()
        errorCard = buildErrorCard()

        root.addView(
            viewportContainer,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT,
                Gravity.CENTER
            )
        )
        root.addOnLayoutChangeListener { _, l, t, r, b, ol, ot, orr, ob ->
            if (r - l != orr - ol || b - t != ob - ot) root.post { fitViewportToStream() }
        }
        root.addView(
            hudView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                gravity = Gravity.TOP or Gravity.START
                setMargins(24, 24, 24, 24)
            }
        )
        root.addView(
            edgePill,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                gravity = Gravity.TOP or Gravity.END
                setMargins(24, 24, 24, 24)
            }
        )
        root.addView(
            errorCard,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT
            ).apply {
                gravity = Gravity.CENTER
                setMargins(48, 48, 48, 48)
            }
        )

        setContentView(root)
        enableImmersiveFullscreen()
    }

    private fun buildErrorCard(): LinearLayout {
        val bg = GradientDrawable().apply {
            setColor(0xEE171C26.toInt())
            cornerRadius = 28f
            setStroke(2, 0xFF2D3748.toInt())
        }
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            background = bg
            setPadding(40, 32, 40, 32)
            gravity = Gravity.CENTER_HORIZONTAL
            visibility = View.GONE
        }
        errorMsgView = TextView(this).apply {
            setTextColor(Color.WHITE)
            textSize = 15f
            gravity = Gravity.CENTER
            setPadding(0, 0, 0, 24)
        }
        val btnRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER
        }
        errorPrimaryBtn = Button(this).apply {
            text = "Retry"
            setTextColor(Color.WHITE)
            setBackgroundColor(0xFF4F46E5.toInt())
            setPadding(28, 14, 28, 14)
        }
        val backBtn = Button(this).apply {
            text = "Back"
            setTextColor(Color.WHITE)
            setBackgroundColor(0xFF334155.toInt())
            setPadding(28, 14, 28, 14)
            setOnClickListener { finish() }
        }
        btnRow.addView(
            errorPrimaryBtn,
            LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.WRAP_CONTENT,
                LinearLayout.LayoutParams.WRAP_CONTENT
            ).apply { setMargins(0, 0, 20, 0) }
        )
        btnRow.addView(backBtn)
        card.addView(errorMsgView)
        card.addView(btnRow)
        return card
    }

    private fun buildEdgePill(): LinearLayout {
        val pillBg = GradientDrawable().apply {
            setColor(0xBB161B24.toInt())
            cornerRadius = 32f
        }
        val container = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            background = pillBg
            setPadding(12, 6, 12, 6)
            gravity = Gravity.CENTER_VERTICAL
        }

        val actionsRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            visibility = View.GONE
        }

        fun makeActionBtn(label: String, onClick: () -> Unit): Button {
            return Button(this).apply {
                text = label
                textSize = 11f
                setTextColor(Color.WHITE)
                setBackgroundColor(Color.TRANSPARENT)
                setPadding(14, 4, 14, 4)
                minWidth = 0
                minimumWidth = 0
                minHeight = 0
                minimumHeight = 0
                setOnClickListener { onClick() }
            }
        }

        modeBtn = makeActionBtn(inputController.touchMode.label) {
            val modes = InputController.TouchInputMode.entries
            val next = modes[(inputController.touchMode.ordinal + 1) % modes.size]
            inputController.touchMode = next
            modeBtn.text = next.label
        }
        resetZoomBtn = makeActionBtn("1x") {
            inputController.resetZoom()
        }.apply { visibility = View.GONE }

        actionsRow.addView(modeBtn)
        actionsRow.addView(resetZoomBtn)
        actionsRow.addView(
            makeActionBtn("Undo") {
                client?.sendRelativeInput(
                    UltraProtocol.RelativeInput(
                        kind = UltraProtocol.REL_KIND_KEY_CHORD,
                        buttonsOrMods = UltraProtocol.MOD_CTRL,
                        dxOrVk = 0x5A
                    )
                )
            }
        )
        actionsRow.addView(
            makeActionBtn("Redo") {
                client?.sendRelativeInput(
                    UltraProtocol.RelativeInput(
                        kind = UltraProtocol.REL_KIND_KEY_CHORD,
                        buttonsOrMods = UltraProtocol.MOD_CTRL,
                        dxOrVk = 0x59
                    )
                )
            }
        )
        actionsRow.addView(
            makeActionBtn("HUD") {
                showHud = !showHud
                hudView.visibility = if (showHud) View.VISIBLE else View.GONE
            }
        )
        actionsRow.addView(
            makeActionBtn("Cursor") {
                cursorOverlayEnabled = !cursorOverlayEnabled
                cursorOverlay.setOverlayEnabled(cursorOverlayEnabled)
            }
        )
        actionsRow.addView(
            makeActionBtn("Key") {
                client?.requestIdr()
            }
        )
        actionsRow.addView(
            makeActionBtn("Exit") {
                finish()
            }
        )

        val toggleBtn = makeActionBtn("UD") {
            pillExpanded = !pillExpanded
            actionsRow.visibility = if (pillExpanded) View.VISIBLE else View.GONE
        }

        container.addView(toggleBtn)
        container.addView(actionsRow)
        return container
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        activeHolder = holder
        val initialMode = intent.getStringExtra("displayMode") ?: "mirror"
        startStream(holder, initialMode)
    }

    private fun startStream(holder: SurfaceHolder, displayMode: String) {
        client?.stop()
        client = null
        currentDisplayMode = displayMode
        runOnUiThread {
            errorCard.visibility = View.GONE
            hudView.text = "Connecting..."
            hudView.visibility = if (showHud) View.VISIBLE else View.GONE
        }

        val hostIp = intent.getStringExtra("hostIp") ?: "127.0.0.1"
        val port = intent.getIntExtra("port", UltraProtocol.DEFAULT_PORT)
        val useAdb = intent.getBooleanExtra("useAdbTcp", false)
        val fps = intent.getIntExtra("targetFps", 120)
        val maxKbps = intent.getIntExtra("maxBitrateKbps", 40_000)
        val preferHevc = intent.getBooleanExtra("preferHevc", true)
        val extendPosition = intent.getStringExtra("extendPosition") ?: "right"
        val pairingPin = intent.getStringExtra("pairingPin") ?: ""
        val hostPubKeyB64 = intent.getStringExtra("hostPubKeyB64") ?: ""
        val rawLan = intent.getBooleanExtra("rawLan", false)
        val hostNameExtra = intent.getStringExtra("hostName") ?: hostIp

        val rawW: Int
        val rawH: Int
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bounds = windowManager.maximumWindowMetrics.bounds
            rawW = bounds.width()
            rawH = bounds.height()
        } else {
            val metrics = resources.displayMetrics
            rawW = metrics.widthPixels
            rawH = metrics.heightPixels
        }
        val reqW = (maxOf(rawW, rawH) and 1.inv()).coerceAtLeast(640)
        val reqH = (minOf(rawW, rawH) and 1.inv()).coerceAtLeast(360)

        val streamClient = StreamClient(
            context = applicationContext,
            hostIp = hostIp,
            port = port,
            useAdbTcp = useAdb,
            width = reqW,
            height = reqH,
            targetFps = fps,
            preferHevc = preferHevc,
            maxBitrateKbps = maxKbps,
            monitorIndex = 0,
            displayMode = displayMode,
            extendPosition = extendPosition,
            pairingPin = pairingPin,
            hostPubKeyB64 = hostPubKeyB64,
            rawLan = rawLan || useAdb,
            onHandshakeAck = { ack ->
                if (!useAdb) {
                    PairedHostStore(applicationContext).save(
                        SavedHost(
                            hostName = ack.deviceName.ifBlank { hostNameExtra },
                            ip = hostIp,
                            port = port,
                            pin = pairingPin,
                            hostPubKeyB64 = ack.pubKeyB64.ifBlank { hostPubKeyB64 },
                            rawLan = ack.rawLan
                        )
                    )
                }
                runOnUiThread {
                    errorCard.visibility = View.GONE
                    val isHevc = ack.codecs.any { it.equals("hevc", ignoreCase = true) }
                    inputController.streamWidth = ack.width
                    inputController.streamHeight = ack.height
                    restartDecoder(holder.surface, ack.width, ack.height, isHevc)
                    fitViewportToStream()
                }
            },
            onFrame = { frame ->
                val isHevc = (frame.flags and UltraProtocol.FLAG_CODEC_HEVC) != 0
                var active = decoder
                if (active == null) {
                    val latch = java.util.concurrent.CountDownLatch(1)
                    runOnUiThread {
                        restartDecoder(holder.surface, reqW, reqH, isHevc)
                        latch.countDown()
                    }
                    latch.await(500, java.util.concurrent.TimeUnit.MILLISECONDS)
                    active = decoder
                }
                active?.submitFrame(frame)
            },
            onCursor = { pos ->
                cursorOverlay.updateRemoteCursor(pos)
            },
            onCursorShape = { shape ->
                cursorOverlay.updateRemoteShape(shape)
            },
            onMetrics = { m ->
                runOnUiThread {
                    if (showHud) {
                        hudView.text =
                            "${m.linkLabel} (${m.displayMode}) | ${m.fps} fps | ${"%.1f".format(m.bitrateMbps)} Mbps | " +
                            "RTT ${"%.1f".format(m.rttMs)} ms | Dec ${"%.1f".format(m.decodeMs)} ms | " +
                            "Loss ${"%.1f".format(m.lossPct)}% | FEC ${m.fecRecoveredCount}"
                    }
                }
            },
            onError = { msg, code ->
                runOnUiThread {
                    hudView.visibility = View.VISIBLE
                    hudView.text = "Disconnected: $msg"
                    val isExtendError = isExtendErrorCode(code)
                    errorMsgView.text = if (isExtendError) {
                        "Extend Mode unavailable.\n\n$msg\n\nMirror Mode works without a second monitor."
                    } else {
                        "Disconnected:\n$msg"
                    }
                    if (isExtendError) {
                        errorPrimaryBtn.text = "Switch to Mirror Mode"
                        errorPrimaryBtn.setOnClickListener {
                            getSharedPreferences("ultra_display_prefs", MODE_PRIVATE)
                                .edit().putString("display_mode", "mirror").apply()
                            activeHolder?.let { h -> startStream(h, "mirror") }
                        }
                    } else {
                        errorPrimaryBtn.text = "Retry"
                        errorPrimaryBtn.setOnClickListener {
                            activeHolder?.let { h -> startStream(h, currentDisplayMode) }
                        }
                    }
                    errorCard.visibility = View.VISIBLE
                }
            }
        )
        client = streamClient
        streamClient.start()
    }

    private fun restartDecoder(surface: android.view.Surface, w: Int, h: Int, isHevc: Boolean) {
        if (decoder != null && streamWidth == w && streamHeight == h && currentIsHevc == isHevc) {
            return
        }
        decoder?.stop()
        streamWidth = w
        streamHeight = h
        currentIsHevc = isHevc
        decoder = LowLatencyDecoder(
            surface = surface,
            width = w,
            height = h,
            isHevc = isHevc,
            onDecodeSampleUs = { decodeUs ->
                client?.updateDecodeUs(decodeUs)
            },
            onRequestIdr = {
                client?.requestIdr()
            }
        ).apply { start() }
    }

    /**
     * Letterboxes the video (and cursor overlay) to the stream's aspect ratio, centred, so the
     * picture is never stretched and matches the letterbox math in [StylusMath.viewToNormalized].
     */
    private fun fitViewportToStream() {
        val parent = viewportContainer.parent as? View ?: return
        val pw = parent.width
        val ph = parent.height
        if (pw <= 0 || ph <= 0 || streamWidth <= 0 || streamHeight <= 0) return
        val (w, h) = StylusMath.fitInside(pw, ph, streamWidth, streamHeight)
        val lp = viewportContainer.layoutParams as FrameLayout.LayoutParams
        if (lp.width == w && lp.height == h) return
        lp.width = w
        lp.height = h
        lp.gravity = Gravity.CENTER
        viewportContainer.layoutParams = lp
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {}

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        client?.stop()
        client = null
        decoder?.stop()
        decoder = null
    }

    override fun finish() {
        setResult(RESULT_OK, Intent().putExtra(EXTRA_SUPPRESS_AUTO_CONNECT, true))
        super.finish()
    }

    override fun onDestroy() {
        super.onDestroy()
        client?.stop()
        decoder?.stop()
    }

    private fun requestHighestRefreshRate() {
        val display = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) display else {
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay
        }
        val bestMode = display?.supportedModes?.maxByOrNull { it.refreshRate } ?: return
        val params = window.attributes
        params.preferredDisplayModeId = bestMode.modeId
        window.attributes = params
    }

    private fun enableImmersiveFullscreen() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.insetsController?.let { ctrl ->
                ctrl.hide(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
                ctrl.systemBarsBehavior =
                    WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = (
                View.SYSTEM_UI_FLAG_FULLSCREEN
                    or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                    or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                )
        }
    }
}
