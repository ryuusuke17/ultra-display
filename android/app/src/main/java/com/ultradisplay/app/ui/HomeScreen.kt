package com.ultradisplay.app.ui

import android.content.Intent
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.History
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Usb
import androidx.compose.material.icons.rounded.Wifi
import androidx.compose.material.icons.rounded.WifiTethering
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.ultradisplay.app.protocol.UltraProtocol
import com.ultradisplay.app.transport.DiscoveredHost
import com.ultradisplay.app.transport.LinkKind
import com.ultradisplay.app.transport.PairedHostStore
import com.ultradisplay.app.transport.SavedHost
import com.ultradisplay.app.ui.theme.ThemeChoice
import com.ultradisplay.app.ui.theme.UltraTheme
import kotlinx.coroutines.delay

private enum class Screen { CONNECT, SETTINGS }

/**
 * App root: the Connect screen, with Settings one tap away. Settings are saved as soon as
 * they change and apply to the next connection.
 */
@Composable
fun HomeScreen(
    hosts: List<DiscoveredHost>,
    suppressAutoConnect: Boolean = false,
    savedHostsVersion: Int = 0,
    onResetAutoConnectSuppress: () -> Unit = {},
    onThemeChange: (ThemeChoice) -> Unit = {},
    /** One-line status from the last session (e.g. "The PC ended the connection"), or null. */
    statusMessage: String? = null,
    onDismissStatus: () -> Unit = {},
    onConnect: (StreamLaunchConfig) -> Unit
) {
    val context = LocalContext.current
    val isTablet = LocalConfiguration.current.smallestScreenWidthDp >= 600
    var settings by remember { mutableStateOf(AppPrefs.load(context, isTablet)) }
    val update: (UserSettings) -> Unit = { s ->
        if (s.theme != settings.theme) onThemeChange(s.theme)
        settings = s
        AppPrefs.save(context, s)
    }
    // The stream screen can change settings too (e.g. the touch mode), so reload after each session.
    LaunchedEffect(savedHostsVersion) { settings = AppPrefs.load(context, isTablet) }
    var screen by rememberSaveable { mutableStateOf(Screen.CONNECT) }

    val configFor: (ip: String, port: Int, adb: Boolean, name: String) -> StreamLaunchConfig = { ip, port, adb, name ->
        StreamLaunchConfig(
            hostIp = ip,
            port = port,
            useAdbTcp = adb,
            targetFps = settings.targetFps,
            maxBitrateKbps = settings.bitrateMbps * 1000,
            preferHevc = settings.preferHevc,
            showHud = settings.showHud,
            hardwareCursor = settings.hardwareCursor,
            pressureCurve = settings.pressureCurve,
            palmRejection = settings.palmRejection,
            sideButton = settings.sideButton,
            touchMode = settings.touchMode,
            displayMode = settings.displayMode,
            extendPosition = settings.extendPosition,
            pairingPin = "",
            hostPubKeyB64 = "",
            rawLan = true,
            hostName = name,
            resolution = settings.resolution
        )
    }
    val connectHost: (DiscoveredHost) -> Unit = { h ->
        onConnect(configFor(h.ip, h.port, h.linkKind == LinkKind.USB_ADB, h.hostName))
    }

    // Auto-connect once per USB attach; leaving the stream screen suppresses it until the cable is replugged.
    val usbHost = hosts.firstOrNull { it.linkKind == LinkKind.USB_ADB }
    var autoConnectDispatched by remember { mutableStateOf(false) }
    LaunchedEffect(usbHost?.id, settings.autoConnectUsb, suppressAutoConnect) {
        if (usbHost == null) {
            autoConnectDispatched = false
            onResetAutoConnectSuppress()
        } else if (suppressAutoConnect) {
            autoConnectDispatched = false
        } else if (settings.autoConnectUsb && !autoConnectDispatched) {
            autoConnectDispatched = true
            connectHost(usbHost)
        }
    }

    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        when (screen) {
            Screen.CONNECT -> ConnectScreen(
                hosts = hosts,
                settings = settings,
                savedHostsVersion = savedHostsVersion,
                statusMessage = statusMessage,
                onDismissStatus = onDismissStatus,
                onSettingsChange = update,
                onOpenSettings = { screen = Screen.SETTINGS },
                onConnectHost = connectHost,
                onConnectAddress = { ip, port, name -> onConnect(configFor(ip, port, false, name)) }
            )
            Screen.SETTINGS -> {
                BackHandler { screen = Screen.CONNECT }
                SettingsScreen(
                    settings = settings,
                    isTablet = isTablet,
                    onChange = update,
                    onBack = { screen = Screen.CONNECT }
                )
            }
        }
    }
}

@Composable
private fun ConnectScreen(
    hosts: List<DiscoveredHost>,
    settings: UserSettings,
    savedHostsVersion: Int,
    statusMessage: String?,
    onDismissStatus: () -> Unit,
    onSettingsChange: (UserSettings) -> Unit,
    onOpenSettings: () -> Unit,
    onConnectHost: (DiscoveredHost) -> Unit,
    onConnectAddress: (ip: String, port: Int, name: String) -> Unit
) {
    val context = LocalContext.current
    val store = remember(context) { PairedHostStore(context) }
    var savedVersion by remember { mutableStateOf(0) }
    val saved = remember(savedHostsVersion, savedVersion) {
        store.loadAll().filter { it.ip.isNotBlank() && it.ip != "127.0.0.1" }
    }
    // Saved PCs that are not already in the discovered list.
    // (A PC found under its saved name but a new address counts as found.)
    val offlineSaved = saved.filter { s -> hosts.none { it.ip == s.ip || it.hostName == s.hostName } }
    var showIpDialog by rememberSaveable { mutableStateOf(false) }
    var forgetTarget by remember { mutableStateOf<SavedHost?>(null) }

    Box(Modifier.fillMaxSize().systemBarsPadding(), contentAlignment = Alignment.TopCenter) {
        LazyColumn(
            modifier = Modifier.widthIn(max = 760.dp).fillMaxSize(),
            contentPadding = PaddingValues(horizontal = 20.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    BrandMark(44.dp)
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text("Ultra Display", style = MaterialTheme.typography.headlineSmall)
                        Text(
                            "Use this device as a screen for your PC",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    IconButton(onClick = onOpenSettings, modifier = Modifier.size(48.dp)) {
                        Icon(Icons.Rounded.Settings, contentDescription = "Settings")
                    }
                }
            }

            if (statusMessage != null) {
                item { SessionStatusBanner(statusMessage, onDismissStatus) }
            }

            item { SetupSummary(settings, onOpenSettings) }

            item { SectionLabel("Nearby PCs") }
            if (hosts.isEmpty()) {
                item { ScanningCard() }
            } else {
                items(hosts, key = { it.id }) { host ->
                    HostCard(host, autoConnect = settings.autoConnectUsb, onConnect = { onConnectHost(host) })
                }
            }

            item {
                SectionCard {
                    SwitchRow(
                        title = "Connect automatically over USB",
                        detail = "Starts as soon as a USB cable to the PC is plugged in",
                        checked = settings.autoConnectUsb,
                        onChange = { onSettingsChange(settings.copy(autoConnectUsb = it)) }
                    )
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = { showIpDialog = true }, modifier = Modifier.weight(1f).heightIn(min = 48.dp)) {
                            Icon(Icons.Rounded.Keyboard, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Enter PC address")
                        }
                        OutlinedButton(
                            onClick = { context.startActivity(Intent(Settings.ACTION_WIRELESS_SETTINGS)) },
                            modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                        ) {
                            Icon(Icons.Rounded.WifiTethering, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(8.dp))
                            Text("Tethering")
                        }
                    }
                }
            }

            if (offlineSaved.isNotEmpty()) {
                item { SectionLabel("Recent PCs") }
                items(offlineSaved, key = { "saved-" + it.key }) { s ->
                    SavedHostRow(
                        host = s,
                        onConnect = { onConnectAddress(s.ip, s.port, s.hostName) },
                        onForget = { forgetTarget = s }
                    )
                }
            }
            item { Spacer(Modifier.height(24.dp)) }
        }
    }

    if (showIpDialog) {
        ConnectByAddressDialog(
            // Pre-fill the last address but the standard port: a saved fallback port is often stale.
            initial = saved.firstOrNull()?.copy(port = com.ultradisplay.app.protocol.UltraProtocol.DEFAULT_PORT),
            onDismiss = { showIpDialog = false },
            onConnect = { ip, port ->
                showIpDialog = false
                val name = hosts.firstOrNull { it.ip == ip }?.hostName
                    ?: saved.firstOrNull { it.ip == ip }?.hostName
                    ?: ip
                onConnectAddress(ip, port, name)
            }
        )
    }
    forgetTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { forgetTarget = null },
            title = { Text("Forget ${target.hostName}?") },
            text = { Text("It will be removed from Recent PCs. You can connect to it again at any time.") },
            confirmButton = {
                TextButton(onClick = {
                    store.remove(target.key)
                    savedVersion++
                    forgetTarget = null
                }) { Text("Forget") }
            },
            dismissButton = { TextButton(onClick = { forgetTarget = null }) { Text("Cancel") } }
        )
    }
}

/** "Mirror · Smooth (120 Hz)" with a shortcut to Settings, so the next connection holds no surprises. */
@Composable
private fun SetupSummary(settings: UserSettings, onOpenSettings: () -> Unit) {
    val mode = if (settings.displayMode == "extend") {
        "Second screen, ${positionLabel(settings.extendPosition).lowercase()} of the PC"
    } else {
        "Mirror the PC screen"
    }
    val quality = QualityPreset.matching(settings.targetFps, settings.bitrateMbps)?.label ?: "Custom"
    val context = LocalContext.current
    val size = remember(settings.resolution) {
        val (w, h) = nativeScreenSize(context)
        settings.resolution.sizeFor(w, h)
    }
    Surface(
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.primaryContainer,
        modifier = Modifier.fillMaxWidth().clickable(onClick = onOpenSettings)
    ) {
        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    "NEXT CONNECTION",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.75f)
                )
                Text(mode, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onPrimaryContainer)
                Text(
                    "$quality · ${size.first}×${size.second} · ${settings.targetFps} Hz · ${settings.bitrateMbps} Mbps",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.85f)
                )
            }
            TextButton(
                onClick = onOpenSettings,
                colors = ButtonDefaults.textButtonColors(
                    contentColor = MaterialTheme.colorScheme.onPrimaryContainer
                )
            ) { Text("Change", fontWeight = FontWeight.SemiBold) }
        }
    }
}

@Composable
private fun ScanningCard() {
    var showHelp by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(8_000)
        showHelp = true
    }
    SectionCard {
        Text("Looking for PCs…", style = MaterialTheme.typography.titleMedium)
        LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
        Text(
            "Searching Wi-Fi, hotspot and USB.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
        if (showHelp) {
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Text("Not finding your PC?", style = MaterialTheme.typography.titleSmall)
            HelpStep(1, "Open Ultra Display on your Windows PC.")
            HelpStep(2, "Connect this device and the PC to the same Wi-Fi network.")
            HelpStep(3, "Or plug in a USB cable with USB debugging turned on: it connects by itself.")
            HelpStep(4, "Still nothing? Tap \"Enter PC address\" and type the address shown in the PC app.")
        }
    }
}

@Composable
private fun HelpStep(n: Int, text: String) {
    Row(verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Surface(shape = CircleShape, color = MaterialTheme.colorScheme.secondaryContainer, modifier = Modifier.size(22.dp)) {
            Box(contentAlignment = Alignment.Center) {
                Text("$n", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSecondaryContainer)
            }
        }
        Text(text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
    }
}

private fun linkIcon(kind: LinkKind): ImageVector = when (kind) {
    LinkKind.USB_ADB, LinkKind.USB_TETHER -> Icons.Rounded.Usb
    LinkKind.HOTSPOT -> Icons.Rounded.WifiTethering
    LinkKind.WIFI_LAN -> Icons.Rounded.Wifi
}

@Composable
private fun HostCard(host: DiscoveredHost, autoConnect: Boolean, onConnect: () -> Unit) {
    val status = UltraTheme.status
    val isUsb = host.linkKind == LinkKind.USB_ADB
    Surface(
        onClick = onConnect,
        shape = RoundedCornerShape(20.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        modifier = Modifier.fillMaxWidth()
    ) {
        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Surface(shape = RoundedCornerShape(14.dp), color = MaterialTheme.colorScheme.secondaryContainer, modifier = Modifier.size(48.dp)) {
                Box(contentAlignment = Alignment.Center) {
                    Icon(
                        linkIcon(host.linkKind),
                        contentDescription = host.linkKind.label,
                        tint = MaterialTheme.colorScheme.onSecondaryContainer
                    )
                }
            }
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(host.hostName, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    if (isUsb) host.linkKind.label else "${host.linkKind.label} · ${host.ip}",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    when {
                        host.vddBlocked -> StatusChip("Mirror only", status.warn, status.warnContainer)
                        host.vddInstalled -> StatusChip("Second screen ready", status.ok, status.okContainer)
                    }
                    if (isUsb && autoConnect) {
                        StatusChip("Auto", MaterialTheme.colorScheme.onSecondaryContainer, MaterialTheme.colorScheme.secondaryContainer)
                    }
                }
            }
            Spacer(Modifier.width(8.dp))
            Button(onClick = onConnect, modifier = Modifier.heightIn(min = 48.dp)) { Text("Connect") }
        }
    }
}

@Composable
private fun SavedHostRow(host: SavedHost, onConnect: () -> Unit, onForget: () -> Unit) {
    Surface(
        onClick = onConnect,
        shape = RoundedCornerShape(16.dp),
        color = MaterialTheme.colorScheme.surfaceContainerLow,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant),
        modifier = Modifier.fillMaxWidth()
    ) {
        Row(Modifier.padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Rounded.History, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Spacer(Modifier.width(14.dp))
            Column(Modifier.weight(1f)) {
                Text(host.hostName, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(
                    "${host.ip}:${host.port} · not seen nearby",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            FilledTonalButton(onClick = onConnect, modifier = Modifier.heightIn(min = 40.dp)) { Text("Try") }
            IconButton(onClick = onForget, modifier = Modifier.size(48.dp)) {
                Icon(Icons.Rounded.Delete, contentDescription = "Forget ${host.hostName}")
            }
        }
    }
}

private val IPV4 = Regex("""^((25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)$""")
private val HOSTNAME = Regex("""^[A-Za-z0-9]([A-Za-z0-9-]{0,62})(\.[A-Za-z0-9-]{1,63})*$""")

/** Parses "192.168.1.20" or "192.168.1.20:48790". Returns (host, port) or an error message. */
internal fun parsePcAddress(address: String, portText: String): Pair<Pair<String, Int>?, String?> {
    var host = address.trim()
    var portStr = portText.trim()
    val colon = host.lastIndexOf(':')
    if (colon > 0 && host.count { it == ':' } == 1) {
        portStr = host.substring(colon + 1)
        host = host.substring(0, colon)
    }
    if (host.isEmpty()) return null to "Enter the PC's address"
    val looksNumeric = host.all { it.isDigit() || it == '.' }
    if (looksNumeric && !IPV4.matches(host)) return null to "That isn't a valid address (example: 192.168.1.20)"
    if (!looksNumeric && !HOSTNAME.matches(host)) return null to "That isn't a valid address (example: 192.168.1.20)"
    val port = if (portStr.isEmpty()) UltraProtocol.DEFAULT_PORT else portStr.toIntOrNull()
    if (port == null || port !in 1..65535) return null to "Port must be a number from 1 to 65535"
    return (host to port) to null
}

@Composable
private fun ConnectByAddressDialog(
    initial: SavedHost?,
    onDismiss: () -> Unit,
    onConnect: (String, Int) -> Unit
) {
    var address by rememberSaveable { mutableStateOf(initial?.ip ?: "") }
    var port by rememberSaveable {
        mutableStateOf((initial?.port ?: UltraProtocol.DEFAULT_PORT).toString())
    }
    var error by remember { mutableStateOf<String?>(null) }
    val submit = {
        val (result, err) = parsePcAddress(address, port)
        error = err
        if (result != null) onConnect(result.first, result.second)
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { Icon(Icons.Rounded.Computer, contentDescription = null) },
        title = { Text("Connect to a PC") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(
                    "Type the address shown in the Ultra Display app on your PC (Home > Ways to connect).",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
                OutlinedTextField(
                    value = address,
                    onValueChange = { address = it.trim(); error = null },
                    label = { Text("PC address") },
                    placeholder = { Text("192.168.1.20") },
                    singleLine = true,
                    isError = error != null,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next),
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedTextField(
                    value = port,
                    onValueChange = { v -> port = v.filter { it.isDigit() }.take(5); error = null },
                    label = { Text("Port") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions(onGo = { submit() }),
                    supportingText = {
                        Text(error ?: "Leave as ${UltraProtocol.DEFAULT_PORT} unless the PC app shows another port")
                    },
                    isError = error != null,
                    modifier = Modifier.fillMaxWidth()
                )
            }
        },
        confirmButton = { Button(onClick = submit) { Text("Connect") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Cancel") } }
    )
}

internal fun positionLabel(pos: String): String = when (pos) {
    "left" -> "Left"
    "above" -> "Above"
    "below" -> "Below"
    else -> "Right"
}

/** Why the last session ended, shown at the top of Home until closed or a new connection starts. */
@Composable
private fun SessionStatusBanner(message: String, onDismiss: () -> Unit) {
    Surface(
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
        shape = RoundedCornerShape(20.dp),
        modifier = Modifier.fillMaxWidth()
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier.padding(start = 16.dp, top = 8.dp, bottom = 8.dp, end = 4.dp)
        ) {
            Icon(Icons.Rounded.LinkOff, contentDescription = null)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text("Disconnected", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                Text(message, style = MaterialTheme.typography.bodyMedium)
            }
            IconButton(onClick = onDismiss, modifier = Modifier.size(48.dp)) {
                Icon(Icons.Rounded.Close, contentDescription = "Close")
            }
        }
    }
}
