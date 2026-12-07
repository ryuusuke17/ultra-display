package com.ultradisplay.app.ui

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import com.ultradisplay.app.input.InputController
import com.ultradisplay.app.input.StylusMath
import com.ultradisplay.app.ui.theme.ThemeChoice

/** Everything the stream screen needs to start a session. */
data class StreamLaunchConfig(
    val hostIp: String,
    val port: Int,
    val useAdbTcp: Boolean,
    val targetFps: Int,
    val maxBitrateKbps: Int,
    val preferHevc: Boolean,
    val showHud: Boolean,
    val controlsStyle: ControlsStyle = ControlsStyle.FLOATING,
    val pressureCurve: StylusMath.PressureCurve,
    val palmRejection: InputController.PalmRejectionMode,
    val sideButton: InputController.SideButtonAction,
    val touchMode: InputController.TouchInputMode,
    val displayMode: String,
    val extendPosition: String,
    val pairingPin: String,
    val hostPubKeyB64: String,
    val rawLan: Boolean,
    val hostName: String,
    val resolution: StreamResolution = StreamResolution.FULL
) {
    fun toIntent(context: Context, target: Class<*>): Intent = Intent(context, target).apply {
        putExtra(LaunchExtras.HOST_IP, hostIp)
        putExtra(LaunchExtras.PORT, port)
        putExtra(LaunchExtras.USE_ADB_TCP, useAdbTcp)
        putExtra(LaunchExtras.TARGET_FPS, targetFps)
        putExtra(LaunchExtras.MAX_BITRATE_KBPS, maxBitrateKbps)
        putExtra(LaunchExtras.PREFER_HEVC, preferHevc)
        putExtra(LaunchExtras.SHOW_HUD, showHud)
        putExtra(LaunchExtras.CONTROLS_STYLE, controlsStyle.name)
        putExtra(LaunchExtras.PRESSURE_CURVE, pressureCurve.name)
        putExtra(LaunchExtras.PALM_REJECTION, palmRejection.name)
        putExtra(LaunchExtras.SIDE_BUTTON, sideButton.name)
        putExtra(LaunchExtras.TOUCH_MODE, touchMode.name)
        putExtra(LaunchExtras.DISPLAY_MODE, displayMode)
        putExtra(LaunchExtras.EXTEND_POSITION, extendPosition)
        putExtra(LaunchExtras.PAIRING_PIN, pairingPin)
        putExtra(LaunchExtras.HOST_PUB_KEY, hostPubKeyB64)
        putExtra(LaunchExtras.RAW_LAN, rawLan)
        putExtra(LaunchExtras.HOST_NAME, hostName)
        putExtra(LaunchExtras.RESOLUTION, resolution.name)
    }
}

/** Intent extra keys shared by [com.ultradisplay.app.MainActivity] and [StreamActivity]. */
object LaunchExtras {
    const val HOST_IP = "hostIp"
    const val PORT = "port"
    const val USE_ADB_TCP = "useAdbTcp"
    const val TARGET_FPS = "targetFps"
    const val MAX_BITRATE_KBPS = "maxBitrateKbps"
    const val PREFER_HEVC = "preferHevc"
    const val SHOW_HUD = "showHud"
    const val CONTROLS_STYLE = "controlsStyle"
    const val PRESSURE_CURVE = "pressureCurve"
    const val PALM_REJECTION = "palmRejection"
    const val SIDE_BUTTON = "sideButton"
    const val TOUCH_MODE = "touchMode"
    const val DISPLAY_MODE = "displayMode"
    const val EXTEND_POSITION = "extendPosition"
    const val PAIRING_PIN = "pairingPin"
    const val HOST_PUB_KEY = "hostPubKeyB64"
    const val RAW_LAN = "rawLan"
    const val HOST_NAME = "hostName"
    const val RESOLUTION = "resolution"
}

/** User settings, persisted in SharedPreferences("ultra_display_prefs"). */
data class UserSettings(
    val displayMode: String = "mirror",
    val extendPosition: String = "right",
    val targetFps: Int = 120,
    val bitrateMbps: Int = 40,
    val preferHevc: Boolean = true,
    val showHud: Boolean = false,
    val controlsStyle: ControlsStyle = ControlsStyle.FLOATING,
    val pressureCurve: StylusMath.PressureCurve = StylusMath.PressureCurve.LINEAR,
    val palmRejection: InputController.PalmRejectionMode = InputController.PalmRejectionMode.SMART,
    val sideButton: InputController.SideButtonAction = InputController.SideButtonAction.BARREL,
    val touchMode: InputController.TouchInputMode = InputController.TouchInputMode.DIRECT,
    val autoConnectUsb: Boolean = true,
    val theme: ThemeChoice = ThemeChoice.SYSTEM,
    val resolution: StreamResolution = StreamResolution.FULL,
)

/** How the stream controls appear: a floating button that opens the menu, or a side toolbar. */
enum class ControlsStyle {
    FLOATING,
    TOOLBAR;

    companion object {
        fun fromName(name: String?): ControlsStyle = entries.firstOrNull { it.name == name } ?: FLOATING
    }
}

/**
 * Stream size, as a share of this device's screen. The PC streams at the smaller of this and its
 * own "Resolution" limit, and in Second screen mode it makes the extra monitor this size.
 */
enum class StreamResolution(val label: String, val perMille: Int) {
    FULL("Full", 1000),
    HIGH("High", 750),
    MEDIUM("Medium", 625),
    LOW("Low", 500);

    /** Landscape stream size for a `nativeW x nativeH` screen: same shape, even sides, long side >= 1280. */
    fun sizeFor(nativeW: Int, nativeH: Int): Pair<Int, Int> = scaledSize(nativeW, nativeH, perMille)

    companion object {
        const val MIN_LONG_SIDE = 1280

        fun fromName(name: String?): StreamResolution =
            entries.firstOrNull { it.name == name } ?: FULL

        fun scaledSize(nativeW: Int, nativeH: Int, perMille: Int): Pair<Int, Int> {
            val long = maxOf(nativeW, nativeH, 2)
            val short = minOf(nativeW, nativeH).coerceAtLeast(2)
            val floor = minOf(MIN_LONG_SIDE, long)
            val w = (long.toLong() * perMille / 1000).toInt().coerceIn(floor, long) and 1.inv()
            val h = (w.toLong() * short / long).toInt().coerceAtLeast(2) and 1.inv()
            return w to h
        }
    }
}

/** Quality presets, matching the Windows app's Quality page. */
enum class QualityPreset(val label: String, val detail: String, val fps: Int, val mbps: Int) {
    BATTERY("Battery saver", "60 Hz · lighter on Wi-Fi and battery", 60, 15),
    BALANCED("Balanced", "90 Hz · good for most Wi-Fi", 90, 30),
    SMOOTH("Smooth", "120 Hz · best with USB cable or 5 GHz Wi-Fi", 120, 40);

    companion object {
        fun matching(fps: Int, mbps: Int): QualityPreset? = entries.firstOrNull { it.fps == fps && it.mbps == mbps }
    }
}

object AppPrefs {
    const val FILE = "ultra_display_prefs"
    const val KEY_AUTO_CONNECT_USB = "auto_connect_usb"
    const val KEY_DISPLAY_MODE = "display_mode"
    const val KEY_EXTEND_POSITION = "extend_position"
    const val KEY_TARGET_FPS = "target_fps"
    const val KEY_BITRATE_MBPS = "bitrate_mbps" // stored as Float for compatibility with v0.1.0
    const val KEY_PREFER_HEVC = "prefer_hevc"
    const val KEY_SHOW_HUD = "show_hud"
    const val KEY_CONTROLS_STYLE = "controls_style"
    const val KEY_TOOLBAR_TUCKED = "toolbar_tucked"
    const val KEY_PRESSURE_CURVE = "pressure_curve"
    const val KEY_PALM_REJECTION = "palm_rejection"
    const val KEY_SIDE_BUTTON = "side_button"
    const val KEY_TOUCH_MODE = "touch_mode"
    const val KEY_THEME = "theme"
    const val KEY_RESOLUTION = "resolution"
    const val KEY_ASSIST_EDGE_RIGHT = "assist_edge_right"
    const val KEY_ASSIST_Y = "assist_y_fraction"
    const val KEY_WIFI_HINT_SHOWN = "wifi_hint_shown"

    fun prefs(context: Context): SharedPreferences =
        context.applicationContext.getSharedPreferences(FILE, Context.MODE_PRIVATE)

    fun load(context: Context, isTablet: Boolean): UserSettings {
        val p = prefs(context)
        val d = UserSettings()
        val defaultTouch = if (isTablet) InputController.TouchInputMode.DIRECT else InputController.TouchInputMode.TRACKPAD
        return UserSettings(
            displayMode = p.getString(KEY_DISPLAY_MODE, d.displayMode) ?: d.displayMode,
            extendPosition = p.getString(KEY_EXTEND_POSITION, d.extendPosition) ?: d.extendPosition,
            targetFps = p.getInt(KEY_TARGET_FPS, d.targetFps),
            bitrateMbps = runCatching { p.getFloat(KEY_BITRATE_MBPS, d.bitrateMbps.toFloat()) }
                .getOrDefault(d.bitrateMbps.toFloat()).toInt().coerceIn(5, 100),
            preferHevc = p.getBoolean(KEY_PREFER_HEVC, d.preferHevc),
            showHud = p.getBoolean(KEY_SHOW_HUD, d.showHud),
            controlsStyle = enumOr(p.getString(KEY_CONTROLS_STYLE, null), d.controlsStyle),
            pressureCurve = enumOr(p.getString(KEY_PRESSURE_CURVE, null), d.pressureCurve),
            palmRejection = enumOr(p.getString(KEY_PALM_REJECTION, null), d.palmRejection),
            sideButton = enumOr(p.getString(KEY_SIDE_BUTTON, null), d.sideButton),
            touchMode = enumOr(p.getString(KEY_TOUCH_MODE, null), defaultTouch),
            autoConnectUsb = p.getBoolean(KEY_AUTO_CONNECT_USB, d.autoConnectUsb),
            theme = ThemeChoice.fromKey(p.getString(KEY_THEME, null)),
            resolution = StreamResolution.fromName(p.getString(KEY_RESOLUTION, null)),
        )
    }

    fun save(context: Context, s: UserSettings) {
        prefs(context).edit()
            .putString(KEY_DISPLAY_MODE, s.displayMode)
            .putString(KEY_EXTEND_POSITION, s.extendPosition)
            .putInt(KEY_TARGET_FPS, s.targetFps)
            .putFloat(KEY_BITRATE_MBPS, s.bitrateMbps.toFloat())
            .putBoolean(KEY_PREFER_HEVC, s.preferHevc)
            .putBoolean(KEY_SHOW_HUD, s.showHud)
            .putString(KEY_CONTROLS_STYLE, s.controlsStyle.name)
            .putString(KEY_PRESSURE_CURVE, s.pressureCurve.name)
            .putString(KEY_PALM_REJECTION, s.palmRejection.name)
            .putString(KEY_SIDE_BUTTON, s.sideButton.name)
            .putString(KEY_TOUCH_MODE, s.touchMode.name)
            .putBoolean(KEY_AUTO_CONNECT_USB, s.autoConnectUsb)
            .putString(KEY_THEME, s.theme.key)
            .putString(KEY_RESOLUTION, s.resolution.name)
            .apply()
    }

    private inline fun <reified E : Enum<E>> enumOr(name: String?, fallback: E): E =
        name?.let { n -> runCatching { enumValueOf<E>(n) }.getOrNull() } ?: fallback
}

/** This device's full screen size in pixels (landscape order not guaranteed). */
fun nativeScreenSize(context: Context): Pair<Int, Int> {
    if (android.os.Build.VERSION.SDK_INT >= 30) {
        val wm = context.getSystemService(android.view.WindowManager::class.java)
        if (wm != null) {
            val b = runCatching { wm.maximumWindowMetrics.bounds }.getOrNull()
            if (b != null && b.width() > 0 && b.height() > 0) return b.width() to b.height()
        }
    }
    val dm = context.resources.displayMetrics
    return dm.widthPixels to dm.heightPixels
}
