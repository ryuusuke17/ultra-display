package com.ultradisplay.app.ui

import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.util.TypedValue
import android.os.Build
import android.os.Bundle
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.ViewCompositionStrategy
import com.ultradisplay.app.input.InputController
import com.ultradisplay.app.input.RemoteKeyboardView
import com.ultradisplay.app.input.StylusMath
import com.ultradisplay.app.protocol.UltraProtocol
import com.ultradisplay.app.transport.PairedHostStore
import com.ultradisplay.app.transport.SavedHost
import com.ultradisplay.app.transport.StreamClient
import com.ultradisplay.app.transport.isExtendErrorCode
import com.ultradisplay.app.transport.isHostDisconnectCode
import com.ultradisplay.app.video.LowLatencyDecoder

class StreamActivity : ComponentActivity(), SurfaceHolder.Callback {
    companion object {
        const val EXTRA_SUPPRESS_AUTO_CONNECT = "suppressAutoConnect"
        /** Status line for Home about why the session ended (e.g. the PC disconnected). */
        const val EXTRA_STATUS_MESSAGE = "statusMessage"
    }

    /** Set before finishing so Home can say why the session ended. */
    private var exitStatus: String? = null

    private lateinit var viewportContainer: FrameLayout
    private lateinit var surfaceView: SurfaceView
    private lateinit var cursorOverlay: CursorOverlayView
    private lateinit var hudView: TextView
    private lateinit var overlayView: ComposeView
    private lateinit var assistView: AssistiveFloatingView
    private lateinit var menuView: ComposeView
    private lateinit var toolbarView: ComposeView
    private lateinit var keyboardView: RemoteKeyboardView
    private lateinit var rootView: FrameLayout
    private lateinit var inputController: InputController

    /** State shared with the Compose overlays in StreamOverlays.kt. */
    private val ui = StreamUiState()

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
    /** The PC pointer is drawn only in Trackpad mode (see [applyCursorForMode]). */
    private var cursorOverlayEnabled: Boolean = false
    private var controlsStyle: ControlsStyle = ControlsStyle.FLOATING
    private var hostName: String = ""

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        requestHighestRefreshRate()

        showHud = intent.getBooleanExtra(LaunchExtras.SHOW_HUD, false)
        controlsStyle = ControlsStyle.fromName(intent.getStringExtra(LaunchExtras.CONTROLS_STYLE))

        val curve = runCatching {
            StylusMath.PressureCurve.valueOf(intent.getStringExtra(LaunchExtras.PRESSURE_CURVE) ?: "LINEAR")
        }.getOrDefault(StylusMath.PressureCurve.LINEAR)
        val palm = runCatching {
            InputController.PalmRejectionMode.valueOf(intent.getStringExtra(LaunchExtras.PALM_REJECTION) ?: "SMART")
        }.getOrDefault(InputController.PalmRejectionMode.SMART)
        val sideBtn = runCatching {
            InputController.SideButtonAction.valueOf(intent.getStringExtra(LaunchExtras.SIDE_BUTTON) ?: "BARREL")
        }.getOrDefault(InputController.SideButtonAction.BARREL)
        val touchMode = runCatching {
            InputController.TouchInputMode.valueOf(intent.getStringExtra(LaunchExtras.TOUCH_MODE) ?: "DIRECT")
        }.getOrDefault(InputController.TouchInputMode.DIRECT)
        hostName = intent.getStringExtra(LaunchExtras.HOST_NAME)
            ?: intent.getStringExtra(LaunchExtras.HOST_IP) ?: "your PC"
        ui.showHud.value = showHud
        ui.touchMode.value = touchMode
        cursorOverlayEnabled = touchMode == InputController.TouchInputMode.TRACKPAD
        ui.toolbarTucked.value = AppPrefs.prefs(this).getBoolean(AppPrefs.KEY_TOOLBAR_TUCKED, false)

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
                ui.zoomed.value = zoom > 1.05f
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
            background = GradientDrawable().apply {
                setColor(0xB3060A18.toInt())
                cornerRadius = dp(12f)
            }
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f)
            val h = dp(12f).toInt()
            val v = dp(6f).toInt()
            setPadding(h, v, h, v)
            visibility = View.GONE
        }

        val assist = assistActions()
        assistView = AssistiveFloatingView(this, assist).apply {
            // Shown once placed at its saved position; never in the toolbar style.
            visibility = if (controlsStyle == ControlsStyle.FLOATING) View.INVISIBLE else View.GONE
        }
        menuView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent { if (ui.menuOpen.value) AssistiveMenu(ui, assist) }
            visibility = View.GONE
        }
        val toolbarOnRight = AppPrefs.prefs(this).getBoolean(AppPrefs.KEY_ASSIST_EDGE_RIGHT, true)
        toolbarView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent {
                StreamToolbar(ui, assist, onRight = toolbarOnRight, onTuckedChange = { tucked ->
                    ui.toolbarTucked.value = tucked
                    AppPrefs.prefs(this@StreamActivity).edit().putBoolean(AppPrefs.KEY_TOOLBAR_TUCKED, tucked).apply()
                })
            }
            visibility = if (controlsStyle == ControlsStyle.TOOLBAR) View.VISIBLE else View.GONE
        }
        keyboardView = RemoteKeyboardView(
            this,
            sendText = { unit ->
                client?.sendRelativeInput(
                    UltraProtocol.RelativeInput(kind = UltraProtocol.REL_KIND_TEXT, buttonsOrMods = 0, dxOrVk = unit)
                )
            },
            sendKey = { vk -> sendChord(0, vk) }
        )
        overlayView = ComposeView(this).apply {
            setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnViewTreeLifecycleDestroyed)
            setContent { StreamOverlay(ui, overlayActions()) }
            visibility = View.GONE
        }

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
                val m = dp(12f).toInt()
                setMargins(m, m, m, m)
            }
        )
        // Full-screen while connecting or after an error (blocks input to the empty stream underneath).
        root.addView(
            overlayView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )
        // The floating button is a small view moved with translationX/Y, so it never covers
        // (or steals touches from) the rest of the PC screen.
        root.addView(
            assistView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.TOP or Gravity.START
            )
        )
        // Toolbar style: a wrap-content bar on the saved side, so only the bar takes touches.
        root.addView(
            toolbarView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
                Gravity.CENTER_VERTICAL or (if (toolbarOnRight) Gravity.END else Gravity.START)
            )
        )
        // Invisible 1 px target for the tablet keyboard (see RemoteKeyboardView).
        root.addView(keyboardView, FrameLayout.LayoutParams(1, 1, Gravity.TOP or Gravity.START))
        // Full-screen only while the menu is open.
        root.addView(
            menuView,
            FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.MATCH_PARENT,
                FrameLayout.LayoutParams.MATCH_PARENT
            )
        )
        root.addOnLayoutChangeListener { _, l, t, r, b, ol, ot, orr, ob ->
            if (r - l != orr - ol || b - t != ob - ot) root.post { placeAssistFromPrefs() }
        }
        assistView.addOnLayoutChangeListener { _, l, t, r, b, ol, ot, orr, ob ->
            if (r - l != orr - ol || b - t != ob - ot) root.post { placeAssistFromPrefs() }
        }
        rootView = root

        setContentView(root)
        enableImmersiveFullscreen()
    }

    private fun dp(v: Float): Float = v * resources.displayMetrics.density

    private fun sendChord(mods: Int, vk: Int) {
        client?.sendRelativeInput(
            UltraProtocol.RelativeInput(
                kind = UltraProtocol.REL_KIND_KEY_CHORD,
                buttonsOrMods = mods,
                dxOrVk = vk
            )
        )
    }

    private fun assistActions() = AssistiveActions(
        onDrag = { dx, dy ->
            assistView.animate().cancel()
            assistView.translationX = (assistView.translationX + dx).coerceIn(0f, maxAssistX())
            assistView.translationY = (assistView.translationY + dy).coerceIn(minAssistY(), maxAssistY())
        },
        onDragEnd = { snapAssistToEdge() },
        onMenuOpenChanged = { open -> setMenuOpen(open, keysOnly = false) },
        onOpenShortcuts = { setMenuOpen(true, keysOnly = true) },
        onCycleTouchMode = {
            val modes = InputController.TouchInputMode.entries
            val next = modes[(inputController.touchMode.ordinal + 1) % modes.size]
            inputController.touchMode = next
            ui.touchMode.value = next
            applyCursorForMode(next)
            // Remember it for the next connection too.
            AppPrefs.prefs(this).edit().putString(AppPrefs.KEY_TOUCH_MODE, next.name).apply()
        },
        onResetZoom = { inputController.resetZoom() },
        onToggleHud = {
            showHud = !showHud
            ui.showHud.value = showHud
            AppPrefs.prefs(this).edit().putBoolean(AppPrefs.KEY_SHOW_HUD, showHud).apply()
            updateHudVisibility()
        },
        onShowKeyboard = { keyboardView.show() },
        onRefreshImage = { client?.requestIdr() },
        onKeyChord = { mods, vk -> sendChord(mods, vk) },
        onExit = { finish() }
    )

    private fun setMenuOpen(open: Boolean, keysOnly: Boolean) {
        if (open) ui.menuKeysOnly.value = keysOnly
        ui.menuOpen.value = open
        menuView.visibility = if (open) View.VISIBLE else View.GONE
        if (controlsStyle == ControlsStyle.FLOATING) {
            assistView.visibility = if (open) View.INVISIBLE else View.VISIBLE
        }
    }

    /** The PC pointer is only useful when a finger moves it like a mouse: show it in Trackpad mode. */
    private fun applyCursorForMode(mode: InputController.TouchInputMode) {
        cursorOverlayEnabled = mode == InputController.TouchInputMode.TRACKPAD
        cursorOverlay.setOverlayEnabled(cursorOverlayEnabled)
    }

    private fun assistMargin(): Float = dp(8f)

    private fun maxAssistX(): Float =
        (rootView.width - assistView.width - assistMargin()).coerceAtLeast(assistMargin())

    private fun minAssistY(): Float = assistMargin()

    private fun maxAssistY(): Float =
        (rootView.height - assistView.height - assistMargin()).coerceAtLeast(minAssistY())

    /** Puts the floating button at its saved side and height (default: right side, upper quarter). */
    private fun placeAssistFromPrefs() {
        if (rootView.width <= 0 || assistView.width <= 0) return
        val p = AppPrefs.prefs(this)
        val right = p.getBoolean(AppPrefs.KEY_ASSIST_EDGE_RIGHT, true)
        val frac = p.getFloat(AppPrefs.KEY_ASSIST_Y, 0.25f).coerceIn(0f, 1f)
        assistView.translationX = if (right) maxAssistX() else assistMargin()
        assistView.translationY = minAssistY() + (maxAssistY() - minAssistY()) * frac
        if (!ui.menuOpen.value && controlsStyle == ControlsStyle.FLOATING) assistView.visibility = View.VISIBLE
    }

    /** Springs the button to the nearer left/right side and remembers where it is. */
    private fun snapAssistToEdge() {
        val centerX = assistView.translationX + assistView.width / 2f
        val right = centerX > rootView.width / 2f
        val targetX = if (right) maxAssistX() else assistMargin()
        assistView.animate()
            .translationX(targetX)
            .setDuration(220)
            .setInterpolator(android.view.animation.OvershootInterpolator(1.1f))
            .start()
        val span = (maxAssistY() - minAssistY()).coerceAtLeast(1f)
        val frac = ((assistView.translationY - minAssistY()) / span).coerceIn(0f, 1f)
        AppPrefs.prefs(this).edit()
            .putBoolean(AppPrefs.KEY_ASSIST_EDGE_RIGHT, right)
            .putFloat(AppPrefs.KEY_ASSIST_Y, frac)
            .apply()
    }

    private fun overlayActions() = StreamOverlayActions(
        onRetry = { activeHolder?.let { h -> startStream(h, currentDisplayMode) } },
        onUseMirror = {
            AppPrefs.prefs(this).edit().putString(AppPrefs.KEY_DISPLAY_MODE, "mirror").apply()
            activeHolder?.let { h -> startStream(h, "mirror") }
        },
        onChooseAnotherPc = { finish() }
    )

    private fun setOverlay(state: OverlayState) {
        ui.overlay.value = state
        overlayView.visibility = if (state is OverlayState.None) View.GONE else View.VISIBLE
        updateHudVisibility()
    }

    private fun updateHudVisibility() {
        val live = ui.overlay.value is OverlayState.None
        hudView.visibility = if (showHud && live && !hudView.text.isNullOrEmpty()) View.VISIBLE else View.GONE
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        activeHolder = holder
        val initialMode = intent.getStringExtra(LaunchExtras.DISPLAY_MODE) ?: "mirror"
        startStream(holder, initialMode)
    }

    private fun startStream(holder: SurfaceHolder, displayMode: String) {
        client?.stop()
        client = null
        currentDisplayMode = displayMode
        runOnUiThread {
            hudView.text = ""
            setOverlay(OverlayState.Connecting(hostName = hostName, secondScreen = displayMode == "extend"))
        }

        val hostIp = intent.getStringExtra(LaunchExtras.HOST_IP) ?: "127.0.0.1"
        val port = intent.getIntExtra(LaunchExtras.PORT, UltraProtocol.DEFAULT_PORT)
        val useAdb = intent.getBooleanExtra(LaunchExtras.USE_ADB_TCP, false)
        val fps = intent.getIntExtra(LaunchExtras.TARGET_FPS, 120)
        val maxKbps = intent.getIntExtra(LaunchExtras.MAX_BITRATE_KBPS, 40_000)
        val preferHevc = intent.getBooleanExtra(LaunchExtras.PREFER_HEVC, true)
        val extendPosition = intent.getStringExtra(LaunchExtras.EXTEND_POSITION) ?: "right"
        val pairingPin = intent.getStringExtra(LaunchExtras.PAIRING_PIN) ?: ""
        val hostPubKeyB64 = intent.getStringExtra(LaunchExtras.HOST_PUB_KEY) ?: ""
        val rawLan = intent.getBooleanExtra(LaunchExtras.RAW_LAN, false)
        val hostNameExtra = intent.getStringExtra(LaunchExtras.HOST_NAME) ?: hostIp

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
        val resolution = StreamResolution.fromName(intent.getStringExtra(LaunchExtras.RESOLUTION))
        val (scaledW, scaledH) = resolution.sizeFor(rawW, rawH)
        val reqW = scaledW.coerceAtLeast(640)
        val reqH = scaledH.coerceAtLeast(360)

        // One-time tip: 120 Hz over Wi-Fi is often too much when the PC is on Wi-Fi as well.
        val prefs = AppPrefs.prefs(this)
        ui.connectHint.value = if (!useAdb && fps >= 120 && !prefs.getBoolean(AppPrefs.KEY_WIFI_HINT_SHOWN, false)) {
            prefs.edit().putBoolean(AppPrefs.KEY_WIFI_HINT_SHOWN, true).apply()
            "Tip: on Wi-Fi, the Balanced setting (90 Hz) is usually smoother. Change it in Settings > Picture quality."
        } else {
            null
        }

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
                    setOverlay(OverlayState.None)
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
                    hudView.text = buildString {
                        append("${m.linkLabel} · ${m.fps} fps · ${"%.1f".format(m.bitrateMbps)} Mbps · ")
                        append("Delay ${"%.1f".format(m.rttMs)} ms · Decode ${"%.1f".format(m.decodeMs)} ms · ")
                        append("Loss ${"%.1f".format(m.lossPct)}%")
                        if (m.fecRecoveredCount > 0) append(" · Repaired ${m.fecRecoveredCount}")
                    }
                    updateHudVisibility()
                }
            },
            onError = { msg, code ->
                runOnUiThread {
                    // The PC pressed Disconnect: no error card, go straight back to Home with a status.
                    if (isHostDisconnectCode(code)) {
                        if (!isFinishing) {
                            exitStatus = msg
                            finish()
                        }
                        return@runOnUiThread
                    }
                    val (body, details) = splitDetails(msg)
                    setOverlay(
                        OverlayState.Error(
                            message = body,
                            details = details ?: code?.takeIf { it.isNotBlank() },
                            extendFailed = isExtendErrorCode(code)
                        )
                    )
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

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // The keyboard or a dialog can bring the system bars back; hide them again.
        if (hasFocus) enableImmersiveFullscreen()
    }

    override fun finish() {
        if (::keyboardView.isInitialized) keyboardView.hide()
        setResult(
            RESULT_OK,
            Intent()
                .putExtra(EXTRA_SUPPRESS_AUTO_CONNECT, true)
                .putExtra(EXTRA_STATUS_MESSAGE, exitStatus)
        )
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
