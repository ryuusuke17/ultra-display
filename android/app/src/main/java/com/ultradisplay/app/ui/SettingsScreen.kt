package com.ultradisplay.app.ui

import android.content.Context
import android.view.InputDevice
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.RadioButtonUnchecked
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import com.ultradisplay.app.input.InputController
import com.ultradisplay.app.input.StylusMath
import com.ultradisplay.app.ui.theme.ThemeChoice
import kotlin.math.roundToInt

@Composable
fun SettingsScreen(
    settings: UserSettings,
    isTablet: Boolean,
    onChange: (UserSettings) -> Unit,
    onBack: () -> Unit
) {
    val context = LocalContext.current
    val hasStylus = remember { deviceHasStylus() }
    val version = remember { appVersion(context) }

    Box(Modifier.fillMaxSize().systemBarsPadding(), contentAlignment = Alignment.TopCenter) {
        LazyColumn(
            modifier = Modifier.widthIn(max = 760.dp).fillMaxSize(),
            contentPadding = PaddingValues(horizontal = 20.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = onBack, modifier = Modifier.size(48.dp)) {
                        Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "Back")
                    }
                    Spacer(Modifier.width(4.dp))
                    Column {
                        Text("Settings", style = MaterialTheme.typography.headlineSmall)
                        Text(
                            "Changes apply to your next connection",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }

            item { DisplaySection(settings, onChange) }
            item { QualitySection(settings, onChange) }
            item { PenTouchSection(settings, showPen = isTablet || hasStylus, onChange = onChange) }
            item {
                SectionCard(title = "On screen") {
                    FieldLabel("Controls", "How the stream buttons appear")
                    Segmented(
                        options = listOf(
                            ControlsStyle.FLOATING to "Floating button",
                            ControlsStyle.TOOLBAR to "Toolbar"
                        ),
                        selected = settings.controlsStyle,
                        onSelect = { onChange(settings.copy(controlsStyle = it)) }
                    )
                    Text(
                        when (settings.controlsStyle) {
                            ControlsStyle.FLOATING -> "One small button you can drag anywhere. Tap it to open the menu."
                            ControlsStyle.TOOLBAR -> "All buttons in a bar on the side of the screen. Tap the handle to tuck it away."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    SwitchRow(
                        title = "Show connection stats",
                        detail = "Frame rate, speed and delay in a corner of the screen",
                        checked = settings.showHud,
                        onChange = { onChange(settings.copy(showHud = it)) }
                    )
                }
            }
            item {
                SectionCard(title = "Appearance") {
                    Segmented(
                        options = ThemeChoice.entries.map { it to it.label },
                        selected = settings.theme,
                        onSelect = { onChange(settings.copy(theme = it)) }
                    )
                }
            }
            item {
                Row(
                    Modifier.fillMaxWidth().padding(vertical = 8.dp),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    BrandMark(24.dp)
                    Spacer(Modifier.width(8.dp))
                    Text(
                        "Ultra Display $version",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }
}

@Composable
private fun DisplaySection(settings: UserSettings, onChange: (UserSettings) -> Unit) {
    SectionCard(title = "Display", subtitle = "What this device shows") {
        ChoiceCard(
            selected = settings.displayMode != "extend",
            title = "Mirror",
            detail = "Shows the same picture as the PC screen. Works with every PC.",
            onClick = { onChange(settings.copy(displayMode = "mirror")) }
        )
        ChoiceCard(
            selected = settings.displayMode == "extend",
            title = "Second screen",
            detail = "Adds this device as an extra monitor next to the PC screen.",
            onClick = { onChange(settings.copy(displayMode = "extend")) }
        )
        AnimatedVisibility(visible = settings.displayMode == "extend") {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                FieldLabel("Where is this device?", "Moving the mouse past that edge of the PC screen brings it here")
                Segmented(
                    options = listOf("left", "right", "above", "below").map { it to positionLabel(it) },
                    selected = settings.extendPosition,
                    onSelect = { onChange(settings.copy(extendPosition = it)) }
                )
            }
        }
    }
}

@Composable
private fun QualitySection(settings: UserSettings, onChange: (UserSettings) -> Unit) {
    var advanced by rememberSaveable { mutableStateOf(QualityPreset.matching(settings.targetFps, settings.bitrateMbps) == null) }
    val current = QualityPreset.matching(settings.targetFps, settings.bitrateMbps)
    SectionCard(title = "Picture quality", subtitle = "Smoother motion needs a faster connection") {
        QualityPreset.entries.forEach { p ->
            ChoiceCard(
                selected = current == p,
                title = p.label,
                detail = p.detail,
                onClick = { onChange(settings.copy(targetFps = p.fps, bitrateMbps = p.mbps)) }
            )
        }
        val context = LocalContext.current
        val native = remember { nativeScreenSize(context) }
        FieldLabel("Resolution", "Lower sizes are lighter on Wi-Fi. In Second screen mode this is the PC's monitor size.")
        Segmented(
            options = StreamResolution.entries.map { r ->
                val (w, h) = r.sizeFor(native.first, native.second)
                r to "${r.label}\n$w×$h"
            },
            selected = settings.resolution,
            onSelect = { onChange(settings.copy(resolution = it)) }
        )
        TextButton(onClick = { advanced = !advanced }, modifier = Modifier.heightIn(min = 48.dp)) {
            Text(if (advanced) "Hide advanced options" else "Advanced options")
            Spacer(Modifier.width(4.dp))
            Icon(if (advanced) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore, contentDescription = null)
        }
        AnimatedVisibility(visible = advanced) {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                FieldLabel("Frame rate")
                Segmented(
                    options = listOf(60, 90, 120).map { it to "$it Hz" },
                    selected = settings.targetFps,
                    onSelect = { onChange(settings.copy(targetFps = it)) }
                )
                // Local slider state so dragging doesn't write prefs on every frame.
                var mbps by remember(settings.bitrateMbps) { mutableFloatStateOf(settings.bitrateMbps.toFloat()) }
                FieldLabel("Maximum data rate: ${mbps.roundToInt()} Mbps", "Lower this if the picture stutters on Wi-Fi")
                Slider(
                    value = mbps,
                    onValueChange = { mbps = (it / 5f).roundToInt() * 5f },
                    onValueChangeFinished = { onChange(settings.copy(bitrateMbps = mbps.roundToInt())) },
                    valueRange = 10f..100f,
                    steps = 17
                )
                SwitchRow(
                    title = "Use HEVC (H.265)",
                    detail = "Sharper at the same data rate. Turn off if the picture stays black.",
                    checked = settings.preferHevc,
                    onChange = { onChange(settings.copy(preferHevc = it)) }
                )
            }
        }
    }
}

@Composable
private fun PenTouchSection(settings: UserSettings, showPen: Boolean, onChange: (UserSettings) -> Unit) {
    SectionCard(title = if (showPen) "Pen & touch" else "Touch") {
        FieldLabel("Touch", "How your fingers control the PC")
        Segmented(
            options = listOf(
                InputController.TouchInputMode.DIRECT to "Tap to click",
                InputController.TouchInputMode.TRACKPAD to "Trackpad",
                InputController.TouchInputMode.LOCAL_ZOOM to "Zoom"
            ),
            selected = settings.touchMode,
            onSelect = { onChange(settings.copy(touchMode = it)) }
        )
        Text(
            when (settings.touchMode) {
                InputController.TouchInputMode.DIRECT -> "Touch the screen where you want to click, like a touchscreen."
                InputController.TouchInputMode.TRACKPAD -> "Slide a finger to move the pointer; tap to click, two fingers to scroll."
                InputController.TouchInputMode.LOCAL_ZOOM -> "Pinch and drag to zoom in on this device without changing the PC."
            },
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        if (showPen) {
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            FieldLabel("Pen pressure", "How hard you press for a thick line")
            Segmented(
                options = listOf(
                    StylusMath.PressureCurve.SOFT to "Light",
                    StylusMath.PressureCurve.LINEAR to "Normal",
                    StylusMath.PressureCurve.FIRM to "Firm"
                ),
                selected = settings.pressureCurve,
                onSelect = { onChange(settings.copy(pressureCurve = it)) }
            )
            FieldLabel("Ignore my palm", "Stops your hand from clicking while you write")
            Segmented(
                options = listOf(
                    InputController.PalmRejectionMode.SMART to "Smart",
                    InputController.PalmRejectionMode.STYLUS_ONLY to "Pen only (no fingers)",
                    InputController.PalmRejectionMode.OFF to "Off"
                ),
                selected = settings.palmRejection,
                onSelect = { onChange(settings.copy(palmRejection = it)) }
            )
            FieldLabel("Pen side button")
            Segmented(
                options = listOf(
                    InputController.SideButtonAction.BARREL to "Side button",
                    InputController.SideButtonAction.HOLD_TO_ERASE to "Eraser",
                    InputController.SideButtonAction.RIGHT_CLICK to "Right-click",
                    InputController.SideButtonAction.UNDO to "Undo"
                ),
                selected = settings.sideButton,
                onSelect = { onChange(settings.copy(sideButton = it)) }
            )
        }
    }
}

/** A tappable option card with a radio mark, title and one-line explanation. */
@Composable
private fun ChoiceCard(selected: Boolean, title: String, detail: String, onClick: () -> Unit) {
    val cs = MaterialTheme.colorScheme
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = if (selected) cs.primaryContainer else cs.surfaceContainer,
        border = BorderStroke(if (selected) 2.dp else 1.dp, if (selected) cs.primary else cs.outlineVariant),
        modifier = Modifier
            .fillMaxWidth()
            .selectable(selected = selected, role = Role.RadioButton, onClick = onClick)
    ) {
        Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(
                if (selected) Icons.Rounded.CheckCircle else Icons.Rounded.RadioButtonUnchecked,
                contentDescription = null,
                tint = if (selected) cs.primary else cs.onSurfaceVariant
            )
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleSmall, color = if (selected) cs.onPrimaryContainer else cs.onSurface)
                Text(
                    detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (selected) cs.onPrimaryContainer.copy(alpha = 0.8f) else cs.onSurfaceVariant
                )
            }
        }
    }
}

private fun deviceHasStylus(): Boolean = InputDevice.getDeviceIds().any { id ->
    val d = InputDevice.getDevice(id) ?: return@any false
    d.supportsSource(InputDevice.SOURCE_STYLUS)
}

private fun appVersion(context: Context): String = runCatching {
    context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: ""
}.getOrDefault("")
