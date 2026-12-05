package com.ultradisplay.app.ui

import android.content.Context
import android.content.Intent
import android.provider.Settings
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.ultradisplay.app.input.InputController
import com.ultradisplay.app.input.StylusMath
import com.ultradisplay.app.protocol.UltraProtocol
import com.ultradisplay.app.transport.DiscoveredHost
import com.ultradisplay.app.transport.LinkKind
import com.ultradisplay.app.transport.PairedHostStore
import com.ultradisplay.app.transport.SavedHost

data class StreamLaunchConfig(
    val hostIp: String,
    val port: Int,
    val useAdbTcp: Boolean,
    val targetFps: Int,
    val maxBitrateKbps: Int,
    val preferHevc: Boolean,
    val showHud: Boolean,
    val hardwareCursor: Boolean,
    val pressureCurve: StylusMath.PressureCurve,
    val palmRejection: InputController.PalmRejectionMode,
    val sideButton: InputController.SideButtonAction,
    val touchMode: InputController.TouchInputMode,
    val displayMode: String,
    val extendPosition: String,
    val pairingPin: String,
    val hostPubKeyB64: String,
    val rawLan: Boolean,
    val hostName: String
)

@Composable
fun HomeScreen(
    hosts: List<DiscoveredHost>,
    suppressAutoConnect: Boolean = false,
    onResetAutoConnectSuppress: () -> Unit = {},
    onConnect: (StreamLaunchConfig) -> Unit
) {
    val config = LocalConfiguration.current
    val isTablet = config.screenWidthDp >= 600
    val context = LocalContext.current
    val prefs = remember(context) {
        context.getSharedPreferences("ultra_display_prefs", Context.MODE_PRIVATE)
    }
    val pairedStore = remember(context) { PairedHostStore(context) }
    val savedHosts = remember { pairedStore.loadAll().filter { it.ip != "127.0.0.1" } }

    var manualIp by remember { mutableStateOf(savedHosts.firstOrNull()?.ip ?: "192.168.1.100") }
    var manualPortText by remember {
        mutableStateOf((savedHosts.firstOrNull()?.port ?: UltraProtocol.DEFAULT_PORT).toString())
    }
    var autoConnectUsb by remember { mutableStateOf(prefs.getBoolean("auto_connect_usb", true)) }

    var displayMode by remember { mutableStateOf(prefs.getString("display_mode", "mirror") ?: "mirror") }
    var extendPosition by remember { mutableStateOf(prefs.getString("extend_position", "right") ?: "right") }
    var targetFps by remember { mutableIntStateOf(prefs.getInt("target_fps", 120)) }
    var bitrateMbps by remember { mutableFloatStateOf(prefs.getFloat("bitrate_mbps", 40f)) }
    var preferHevc by remember { mutableStateOf(prefs.getBoolean("prefer_hevc", true)) }
    var showHud by remember { mutableStateOf(prefs.getBoolean("show_hud", true)) }
    var hardwareCursor by remember { mutableStateOf(prefs.getBoolean("hardware_cursor", true)) }
    var pressureCurve by remember { mutableStateOf(StylusMath.PressureCurve.LINEAR) }
    var palmRejection by remember { mutableStateOf(InputController.PalmRejectionMode.SMART) }
    var sideButton by remember { mutableStateOf(InputController.SideButtonAction.BARREL) }
    var touchMode by remember {
        mutableStateOf(
            if (isTablet) InputController.TouchInputMode.DIRECT else InputController.TouchInputMode.TRACKPAD
        )
    }
    var autoConnectDispatched by remember { mutableStateOf(false) }

    val launchFromHost: (DiscoveredHost) -> Unit = { host ->
        val isUsbAdb = host.linkKind == LinkKind.USB_ADB
        onConnect(
            StreamLaunchConfig(
                hostIp = host.ip,
                port = host.port,
                useAdbTcp = isUsbAdb,
                targetFps = targetFps,
                maxBitrateKbps = (bitrateMbps * 1000).toInt(),
                preferHevc = preferHevc,
                showHud = showHud,
                hardwareCursor = hardwareCursor,
                pressureCurve = pressureCurve,
                palmRejection = palmRejection,
                sideButton = sideButton,
                touchMode = touchMode,
                displayMode = displayMode,
                extendPosition = extendPosition,
                pairingPin = "",
                hostPubKeyB64 = "",
                rawLan = true,
                hostName = host.hostName
            )
        )
    }

    val usbHost = hosts.firstOrNull { it.linkKind == LinkKind.USB_ADB }
    LaunchedEffect(usbHost?.id, autoConnectUsb, suppressAutoConnect) {
        if (usbHost == null) {
            autoConnectDispatched = false
            onResetAutoConnectSuppress()
        } else if (suppressAutoConnect) {
            autoConnectDispatched = false
        } else if (autoConnectUsb && !autoConnectDispatched) {
            autoConnectDispatched = true
            launchFromHost(usbHost)
        }
    }

    val launchManual: () -> Unit = {
        val ipTrim = manualIp.trim()
        val matchedHost = hosts.firstOrNull { it.ip == ipTrim }
        val saved = savedHosts.firstOrNull { it.ip == ipTrim }
        val parsedPort = manualPortText.toIntOrNull()?.takeIf { it in 1..65535 }
            ?: matchedHost?.port
            ?: saved?.port
            ?: UltraProtocol.DEFAULT_PORT
        val effectivePort = if (matchedHost != null && parsedPort == UltraProtocol.DEFAULT_PORT) {
            matchedHost.port
        } else {
            parsedPort
        }
        onConnect(
            StreamLaunchConfig(
                hostIp = ipTrim,
                port = effectivePort,
                useAdbTcp = false,
                targetFps = targetFps,
                maxBitrateKbps = (bitrateMbps * 1000).toInt(),
                preferHevc = preferHevc,
                showHud = showHud,
                hardwareCursor = hardwareCursor,
                pressureCurve = pressureCurve,
                palmRejection = palmRejection,
                sideButton = sideButton,
                touchMode = touchMode,
                displayMode = displayMode,
                extendPosition = extendPosition,
                pairingPin = "",
                hostPubKeyB64 = "",
                rawLan = true,
                hostName = matchedHost?.hostName ?: saved?.hostName ?: ipTrim
            )
        )
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color(0xFF0E1117))
            .systemBarsPadding()
            .padding(16.dp)
    ) {
        if (isTablet) {
            Row(
                modifier = Modifier.fillMaxSize(),
                horizontalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                Column(
                    modifier = Modifier
                        .weight(1.05f)
                        .fillMaxHeight()
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(12.dp)
                ) {
                    HeaderSection(isTablet = true)
                    HostListSection(
                        hosts = hosts,
                        manualIp = manualIp,
                        onManualIpChange = { manualIp = it },
                        manualPortText = manualPortText,
                        onManualPortChange = { v -> manualPortText = v.filter { it.isDigit() }.take(5) },
                        autoConnectUsb = autoConnectUsb,
                        onAutoConnectUsbChange = { v ->
                            autoConnectUsb = v
                            prefs.edit().putBoolean("auto_connect_usb", v).apply()
                        },
                        onConnectHost = launchFromHost,
                        onConnectManual = launchManual,
                        onOpenTetherSettings = {
                            context.startActivity(Intent(Settings.ACTION_WIRELESS_SETTINGS))
                        }
                    )
                }
                Column(
                    modifier = Modifier
                        .weight(0.95f)
                        .fillMaxHeight()
                        .verticalScroll(rememberScrollState())
                ) {
                    TuningSection(
                        displayMode = displayMode,
                        onDisplayModeChange = { v ->
                            displayMode = v
                            prefs.edit().putString("display_mode", v).apply()
                        },
                        extendPosition = extendPosition,
                        onExtendPositionChange = { v ->
                            extendPosition = v
                            prefs.edit().putString("extend_position", v).apply()
                        },
                        targetFps = targetFps,
                        onFpsChange = { v ->
                            targetFps = v
                            prefs.edit().putInt("target_fps", v).apply()
                        },
                        bitrateMbps = bitrateMbps,
                        onBitrateChange = { v ->
                            bitrateMbps = v
                            prefs.edit().putFloat("bitrate_mbps", v).apply()
                        },
                        preferHevc = preferHevc,
                        onHevcChange = { v ->
                            preferHevc = v
                            prefs.edit().putBoolean("prefer_hevc", v).apply()
                        },
                        showHud = showHud,
                        onHudChange = { v ->
                            showHud = v
                            prefs.edit().putBoolean("show_hud", v).apply()
                        },
                        hardwareCursor = hardwareCursor,
                        onCursorChange = { v ->
                            hardwareCursor = v
                            prefs.edit().putBoolean("hardware_cursor", v).apply()
                        },
                        pressureCurve = pressureCurve,
                        onPressureCurveChange = { pressureCurve = it },
                        palmRejection = palmRejection,
                        onPalmRejectionChange = { palmRejection = it },
                        sideButton = sideButton,
                        onSideButtonChange = { sideButton = it },
                        touchMode = touchMode,
                        onTouchModeChange = { touchMode = it }
                    )
                }
            }
        } else {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                HeaderSection(isTablet = false)
                HostListSection(
                    hosts = hosts,
                    manualIp = manualIp,
                    onManualIpChange = { manualIp = it },
                    manualPortText = manualPortText,
                    onManualPortChange = { v -> manualPortText = v.filter { it.isDigit() }.take(5) },
                    autoConnectUsb = autoConnectUsb,
                    onAutoConnectUsbChange = { v ->
                        autoConnectUsb = v
                        prefs.edit().putBoolean("auto_connect_usb", v).apply()
                    },
                    onConnectHost = launchFromHost,
                    onConnectManual = launchManual,
                    onOpenTetherSettings = {
                        context.startActivity(Intent(Settings.ACTION_WIRELESS_SETTINGS))
                    }
                )
                TuningSection(
                    displayMode = displayMode,
                    onDisplayModeChange = { v ->
                        displayMode = v
                        prefs.edit().putString("display_mode", v).apply()
                    },
                    extendPosition = extendPosition,
                    onExtendPositionChange = { v ->
                        extendPosition = v
                        prefs.edit().putString("extend_position", v).apply()
                    },
                    targetFps = targetFps,
                    onFpsChange = { v ->
                        targetFps = v
                        prefs.edit().putInt("target_fps", v).apply()
                    },
                    bitrateMbps = bitrateMbps,
                    onBitrateChange = { v ->
                        bitrateMbps = v
                        prefs.edit().putFloat("bitrate_mbps", v).apply()
                    },
                    preferHevc = preferHevc,
                    onHevcChange = { v ->
                        preferHevc = v
                        prefs.edit().putBoolean("prefer_hevc", v).apply()
                    },
                    showHud = showHud,
                    onHudChange = { v ->
                        showHud = v
                        prefs.edit().putBoolean("show_hud", v).apply()
                    },
                    hardwareCursor = hardwareCursor,
                    onCursorChange = { v ->
                        hardwareCursor = v
                        prefs.edit().putBoolean("hardware_cursor", v).apply()
                    },
                    pressureCurve = pressureCurve,
                    onPressureCurveChange = { pressureCurve = it },
                    palmRejection = palmRejection,
                    onPalmRejectionChange = { palmRejection = it },
                    sideButton = sideButton,
                    onSideButtonChange = { sideButton = it },
                    touchMode = touchMode,
                    onTouchModeChange = { touchMode = it }
                )
            }
        }
    }
}

@Composable
private fun HeaderSection(isTablet: Boolean) {
    Column {
        Text(
            text = "Ultra Display",
            style = MaterialTheme.typography.headlineMedium,
            color = Color.White,
            fontWeight = FontWeight.Bold
        )
        Text(
            text = if (isTablet) {
                "Tablet Second Display & Windows Ink Canvas"
            } else {
                "Mobile Second Display & Trackpad"
            },
            style = MaterialTheme.typography.bodyMedium,
            color = Color(0xFF9BA3B4)
        )
    }
}

@Composable
private fun HostListSection(
    hosts: List<DiscoveredHost>,
    manualIp: String,
    onManualIpChange: (String) -> Unit,
    manualPortText: String,
    onManualPortChange: (String) -> Unit,
    autoConnectUsb: Boolean,
    onAutoConnectUsbChange: (Boolean) -> Unit,
    onConnectHost: (DiscoveredHost) -> Unit,
    onConnectManual: () -> Unit,
    onOpenTetherSettings: () -> Unit
) {
    Card(
        colors = CardDefaults.cardColors(containerColor = Color(0xFF171C26)),
        shape = RoundedCornerShape(16.dp),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("Available PCs", color = Color.White, fontWeight = FontWeight.SemiBold)
            if (hosts.isEmpty()) {
                Text(
                    "Scanning Wi-Fi, Hotspot, USB Tether, and USB Cable...",
                    color = Color(0xFF9BA3B4),
                    style = MaterialTheme.typography.bodySmall
                )
            } else {
                LazyColumn(
                    modifier = Modifier.height(170.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    items(hosts, key = { it.id }) { host ->
                        val isUsbAdb = host.linkKind == LinkKind.USB_ADB
                        val badges = buildList {
                            add(host.linkKind.label)
                            if (isUsbAdb) {
                                if (autoConnectUsb) add("Auto")
                            } else {
                                add("Direct")
                                if (host.vddInstalled) add("VDD Ready")
                            }
                        }.joinToString(" • ")
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(Color(0xFF212836), RoundedCornerShape(12.dp))
                                .clickable { onConnectHost(host) }
                                .padding(12.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Column(modifier = Modifier.weight(1f)) {
                                Text(host.hostName, color = Color.White, fontWeight = FontWeight.Medium)
                                Text(
                                    "$badges  (${host.ip}:${host.port})",
                                    color = Color(0xFF6EC1E4),
                                    style = MaterialTheme.typography.bodySmall
                                )
                                if (!isUsbAdb && host.vddBlocked) {
                                    Text(
                                        "Extend blocked (ARM64 Secure Boot)",
                                        color = Color(0xFFE6A23C),
                                        style = MaterialTheme.typography.bodySmall
                                    )
                                }
                            }
                            Spacer(Modifier.height(4.dp))
                            Button(onClick = { onConnectHost(host) }) {
                                Text("Connect")
                            }
                        }
                    }
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                OutlinedTextField(
                    value = manualIp,
                    onValueChange = onManualIpChange,
                    label = { Text("Manual PC IP") },
                    singleLine = true,
                    modifier = Modifier.weight(0.68f)
                )
                OutlinedTextField(
                    value = manualPortText,
                    onValueChange = onManualPortChange,
                    label = { Text("Port") },
                    singleLine = true,
                    modifier = Modifier.weight(0.32f)
                )
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("Auto-Connect USB Cable", color = Color.White)
                Switch(checked = autoConnectUsb, onCheckedChange = onAutoConnectUsbChange)
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                Button(onClick = onConnectManual, modifier = Modifier.weight(1f)) {
                    Text("Connect IP")
                }
                OutlinedButton(onClick = onOpenTetherSettings, modifier = Modifier.weight(1f)) {
                    Text("USB Tethering")
                }
            }
        }
    }
}

@Composable
private fun TuningSection(
    displayMode: String,
    onDisplayModeChange: (String) -> Unit,
    extendPosition: String,
    onExtendPositionChange: (String) -> Unit,
    targetFps: Int,
    onFpsChange: (Int) -> Unit,
    bitrateMbps: Float,
    onBitrateChange: (Float) -> Unit,
    preferHevc: Boolean,
    onHevcChange: (Boolean) -> Unit,
    showHud: Boolean,
    onHudChange: (Boolean) -> Unit,
    hardwareCursor: Boolean,
    onCursorChange: (Boolean) -> Unit,
    pressureCurve: StylusMath.PressureCurve,
    onPressureCurveChange: (StylusMath.PressureCurve) -> Unit,
    palmRejection: InputController.PalmRejectionMode,
    onPalmRejectionChange: (InputController.PalmRejectionMode) -> Unit,
    sideButton: InputController.SideButtonAction,
    onSideButtonChange: (InputController.SideButtonAction) -> Unit,
    touchMode: InputController.TouchInputMode,
    onTouchModeChange: (InputController.TouchInputMode) -> Unit
) {
    Card(
        colors = CardDefaults.cardColors(containerColor = Color(0xFF171C26)),
        shape = RoundedCornerShape(16.dp),
        modifier = Modifier.fillMaxWidth()
    ) {
        Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("Display Mode & Low-Latency Settings", color = Color.White, fontWeight = FontWeight.SemiBold)

            Text("Display Mode", color = Color(0xFF9BA3B4), style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("mirror" to "Mirror", "extend" to "Extend").forEach { (mode, label) ->
                    FilterChip(
                        selected = displayMode == mode,
                        onClick = { onDisplayModeChange(mode) },
                        label = { Text(label) }
                    )
                }
            }

            if (displayMode == "extend") {
                Text("Extend Position", color = Color(0xFF9BA3B4), style = MaterialTheme.typography.bodySmall)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf(
                        "right" to "Right",
                        "left" to "Left",
                        "above" to "Above",
                        "below" to "Below"
                    ).forEach { (pos, label) ->
                        FilterChip(
                            selected = extendPosition == pos,
                            onClick = { onExtendPositionChange(pos) },
                            label = { Text(label) }
                        )
                    }
                }
            }

            Text("Target Refresh Rate", color = Color(0xFF9BA3B4), style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(60, 90, 120).forEach { fps ->
                    FilterChip(
                        selected = targetFps == fps,
                        onClick = { onFpsChange(fps) },
                        label = { Text("$fps Hz") }
                    )
                }
            }

            Text(
                "Max Bitrate: ${bitrateMbps.toInt()} Mbps",
                color = Color(0xFF9BA3B4),
                style = MaterialTheme.typography.bodySmall
            )
            Slider(
                value = bitrateMbps,
                onValueChange = onBitrateChange,
                valueRange = 8f..100f
            )

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("Prefer HEVC (H.265)", color = Color.White)
                Switch(checked = preferHevc, onCheckedChange = onHevcChange)
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("Show Live Latency HUD", color = Color.White)
                Switch(checked = showHud, onCheckedChange = onHudChange)
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("Hardware Cursor Overlay (0 ms)", color = Color.White)
                Switch(checked = hardwareCursor, onCheckedChange = onCursorChange)
            }

            Text("Stylus Pressure Curve", color = Color(0xFF9BA3B4), style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(
                    StylusMath.PressureCurve.SOFT to "Soft",
                    StylusMath.PressureCurve.LINEAR to "Linear",
                    StylusMath.PressureCurve.FIRM to "Firm"
                ).forEach { (curve, label) ->
                    FilterChip(
                        selected = pressureCurve == curve,
                        onClick = { onPressureCurveChange(curve) },
                        label = { Text(label) }
                    )
                }
            }

            Text("Palm Rejection", color = Color(0xFF9BA3B4), style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(
                    InputController.PalmRejectionMode.SMART to "Smart",
                    InputController.PalmRejectionMode.STYLUS_ONLY to "Stylus Only",
                    InputController.PalmRejectionMode.OFF to "Off"
                ).forEach { (mode, label) ->
                    FilterChip(
                        selected = palmRejection == mode,
                        onClick = { onPalmRejectionChange(mode) },
                        label = { Text(label) }
                    )
                }
            }

            Text("Stylus Side Button", color = Color(0xFF9BA3B4), style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf(
                    InputController.SideButtonAction.BARREL to "Barrel",
                    InputController.SideButtonAction.HOLD_TO_ERASE to "Erase",
                    InputController.SideButtonAction.RIGHT_CLICK to "Right",
                    InputController.SideButtonAction.UNDO to "Undo"
                ).forEach { (act, label) ->
                    FilterChip(
                        selected = sideButton == act,
                        onClick = { onSideButtonChange(act) },
                        label = { Text(label) }
                    )
                }
            }

            Text("Default Touch Mode", color = Color(0xFF9BA3B4), style = MaterialTheme.typography.bodySmall)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(
                    InputController.TouchInputMode.DIRECT to "Direct Touch",
                    InputController.TouchInputMode.TRACKPAD to "Trackpad"
                ).forEach { (tm, label) ->
                    FilterChip(
                        selected = touchMode == tm,
                        onClick = { onTouchModeChange(tm) },
                        label = { Text(label) }
                    )
                }
            }
        }
    }
}
