package com.ultradisplay.app.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.KeyboardReturn
import androidx.compose.material.icons.automirrored.rounded.Redo
import androidx.compose.material.icons.automirrored.rounded.Undo
import androidx.compose.material.icons.rounded.Analytics
import androidx.compose.material.icons.rounded.Bolt
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.ContentCut
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.DesktopWindows
import androidx.compose.material.icons.rounded.FitScreen
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.SelectAll
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.SwapHoriz
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material.icons.rounded.ZoomIn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.scale
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.ultradisplay.app.input.InputController
import com.ultradisplay.app.ui.theme.Brand
import com.ultradisplay.app.ui.theme.ThemeChoice
import com.ultradisplay.app.ui.theme.UltraDisplayTheme

/** Windows virtual-key codes and modifier bits used by the shortcut tiles. */
private object Vk {
    const val TAB = 0x09
    const val ENTER = 0x0D
    const val ESC = 0x1B
    const val A = 0x41
    const val C = 0x43
    const val D = 0x44
    const val V = 0x56
    const val X = 0x58
    const val Y = 0x59
    const val Z = 0x5A
}

class AssistiveActions(
    /** Finger dragged the button by (dx, dy) pixels. */
    val onDrag: (dx: Float, dy: Float) -> Unit,
    /** Finger let go of the button: snap it to the nearest side. */
    val onDragEnd: () -> Unit,
    val onMenuOpenChanged: (open: Boolean) -> Unit,
    /** Opens the menu straight on the shortcuts page (from the toolbar). */
    val onOpenShortcuts: () -> Unit,
    val onCycleTouchMode: () -> Unit,
    val onResetZoom: () -> Unit,
    val onToggleHud: () -> Unit,
    val onShowKeyboard: () -> Unit,
    val onRefreshImage: () -> Unit,
    /** Sends a key chord to the PC: modifier bits (UltraProtocol.MOD_*) plus a Windows VK (0 = modifiers only). */
    val onKeyChord: (mods: Int, vk: Int) -> Unit,
    val onExit: () -> Unit,
)

private val ButtonFill = Color(0xFF1C1C1E)

private enum class MenuPage { MAIN, KEYS }

/** Full-screen layer shown while the menu is open: dimmed backdrop plus a centred tile panel. */
@Composable
fun AssistiveMenu(ui: StreamUiState, actions: AssistiveActions) {
    UltraDisplayTheme(ThemeChoice.DARK) {
        // Opened from the toolbar's Shortcuts button: only the shortcuts page, and Back closes.
        val keysOnly = ui.menuKeysOnly.value
        var page by remember { mutableStateOf(if (keysOnly) MenuPage.KEYS else MenuPage.MAIN) }
        var confirmExit by remember { mutableStateOf(false) }
        val close = {
            page = MenuPage.MAIN
            actions.onMenuOpenChanged(false)
        }
        val back = { if (keysOnly) close() else page = MenuPage.MAIN }
        BackHandler {
            if (page == MenuPage.KEYS) back() else close()
        }

        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = 0.35f))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = close
                ),
            contentAlignment = Alignment.Center
        ) {
            var shown by remember { mutableStateOf(false) }
            LaunchedEffect(Unit) { shown = true }
            val scale by animateFloatAsState(if (shown) 1f else 0.6f, tween(180), label = "menuScale")
            val fade by animateFloatAsState(if (shown) 1f else 0f, tween(180), label = "menuFade")
            Box(
                Modifier
                    .alpha(fade)
                    .padding(24.dp)
                    .scale(scale)
                    .background(ButtonFill.copy(alpha = 0.9f), RoundedCornerShape(32.dp))
                    // Swallow taps on the panel itself so they don't close the menu.
                    .clickable(
                        interactionSource = remember { MutableInteractionSource() },
                        indication = null,
                        onClick = {}
                    )
                    .padding(18.dp)
            ) {
                AnimatedContent(
                    targetState = page,
                    transitionSpec = { (fadeIn(tween(150)) + scaleIn(initialScale = 0.92f)) togetherWith fadeOut(tween(100)) },
                    label = "menuPage"
                ) { p ->
                    when (p) {
                        MenuPage.MAIN -> TileGrid(
                            streamControls(
                                ui, actions,
                                onShortcuts = { page = MenuPage.KEYS },
                                onDisconnect = { confirmExit = true },
                                close = close
                            )
                        )
                        MenuPage.KEYS -> TileGrid(shortcutTiles(actions, onBack = back, close = close))
                    }
                }
            }
        }

        if (confirmExit) {
            DisconnectDialog(
                onDismiss = { confirmExit = false },
                onConfirm = {
                    confirmExit = false
                    actions.onExit()
                }
            )
        }
    }
}

@Composable
internal fun DisconnectDialog(onDismiss: () -> Unit, onConfirm: () -> Unit) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Disconnect?") },
        text = { Text("This device will stop showing the PC screen.") },
        confirmButton = {
            Button(
                onClick = onConfirm,
                colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error)
            ) { Text("Disconnect") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Keep using") } }
    )
}

/**
 * The main stream buttons, in menu order (3 per row). Shared by the floating button's menu and
 * the side toolbar so both always offer the same things.
 */
internal fun streamControls(
    ui: StreamUiState,
    actions: AssistiveActions,
    onShortcuts: () -> Unit,
    onDisconnect: () -> Unit,
    close: () -> Unit,
): List<Tile> {
    val (modeIcon, modeLabel) = when (ui.touchMode.value) {
        InputController.TouchInputMode.DIRECT -> Icons.Rounded.TouchApp to "Touch"
        InputController.TouchInputMode.TRACKPAD -> Icons.Rounded.Mouse to "Trackpad"
        InputController.TouchInputMode.LOCAL_ZOOM -> Icons.Rounded.ZoomIn to "Zoom"
    }
    return listOf(
        Tile(modeIcon, modeLabel, "Touch mode: $modeLabel. Tap to change.", highlighted = true) { actions.onCycleTouchMode() },
        Tile(Icons.Rounded.Keyboard, "Keyboard", "Type on the PC with this device's keyboard") {
            close()
            actions.onShowKeyboard()
        },
        Tile(Icons.Rounded.Bolt, "Shortcuts", "Copy, paste, Task Manager and more") { onShortcuts() },
        Tile(Icons.AutoMirrored.Rounded.Undo, "Undo", "Undo (Ctrl+Z)") { actions.onKeyChord(MOD_CTRL, Vk.Z) },
        Tile(Icons.AutoMirrored.Rounded.Redo, "Redo", "Redo (Ctrl+Y)") { actions.onKeyChord(MOD_CTRL, Vk.Y) },
        if (ui.zoomed.value) {
            Tile(Icons.Rounded.FitScreen, "Fit", "Zoom back out") { actions.onResetZoom(); close() }
        } else {
            Tile(Icons.Rounded.DesktopWindows, "Desktop", "Show the desktop (Win+D)") { actions.onKeyChord(MOD_WIN, Vk.D); close() }
        },
        Tile(Icons.Rounded.Refresh, "Refresh", "Refresh the picture") { actions.onRefreshImage(); close() },
        Tile(Icons.Rounded.Speed, "Stats", "Connection stats", active = ui.showHud.value) { actions.onToggleHud() },
        Tile(Icons.Rounded.LinkOff, "Disconnect", "Disconnect", danger = true) { onDisconnect() },
    )
}

private fun shortcutTiles(actions: AssistiveActions, onBack: () -> Unit, close: () -> Unit): List<Tile> = listOf(
    Tile(Icons.Rounded.ContentCopy, "Copy", "Copy (Ctrl+C)") { actions.onKeyChord(MOD_CTRL, Vk.C) },
    Tile(Icons.Rounded.ContentPaste, "Paste", "Paste (Ctrl+V)") { actions.onKeyChord(MOD_CTRL, Vk.V) },
    Tile(Icons.Rounded.ContentCut, "Cut", "Cut (Ctrl+X)") { actions.onKeyChord(MOD_CTRL, Vk.X) },
    Tile(Icons.Rounded.SelectAll, "Select all", "Select all (Ctrl+A)") { actions.onKeyChord(MOD_CTRL, Vk.A) },
    Tile(null, "Esc", "Escape key", glyph = "Esc") { actions.onKeyChord(0, Vk.ESC) },
    Tile(Icons.AutoMirrored.Rounded.KeyboardReturn, "Enter", "Enter key") { actions.onKeyChord(0, Vk.ENTER) },
    Tile(Icons.Rounded.SwapHoriz, "Switch app", "Switch app (Alt+Tab)") { actions.onKeyChord(MOD_ALT, Vk.TAB) },
    Tile(Icons.Rounded.Analytics, "Task Manager", "Open Task Manager (Ctrl+Shift+Esc)") {
        actions.onKeyChord(MOD_CTRL or MOD_SHIFT, Vk.ESC)
        close()
    },
    Tile(Icons.AutoMirrored.Rounded.ArrowBack, "Back", "Back") { onBack() },
)

// Mirrors UltraProtocol.MOD_* (kept local so this file has no protocol import in its UI code).
private const val MOD_CTRL = 1 shl 0
private const val MOD_SHIFT = 1 shl 1
private const val MOD_ALT = 1 shl 2
private const val MOD_WIN = 1 shl 3

internal class Tile(
    val icon: ImageVector?,
    val label: String,
    val description: String,
    val active: Boolean? = null,
    val highlighted: Boolean = false,
    val danger: Boolean = false,
    val glyph: String? = null,
    val onClick: () -> Unit,
)

@Composable
private fun TileGrid(tiles: List<Tile>) {
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        tiles.chunked(3).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                row.forEach { TileView(it) }
            }
        }
    }
}

@Composable
private fun TileView(t: Tile) {
    val circle = when {
        t.danger -> Color(0xFFFF453A).copy(alpha = 0.22f)
        t.highlighted || t.active == true -> Brand.Blue.copy(alpha = 0.85f)
        else -> Color.White.copy(alpha = 0.12f)
    }
    val tint = when {
        t.danger -> Color(0xFFFF6961)
        t.active == false -> Color.White.copy(alpha = 0.55f)
        else -> Color.White
    }
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        modifier = Modifier
            .width(96.dp)
            .semantics(mergeDescendants = true) {
                role = Role.Button
                contentDescription = t.description
            }
            .clickable(onClick = t.onClick)
            .padding(vertical = 6.dp)
    ) {
        Box(Modifier.size(56.dp).background(circle, CircleShape), contentAlignment = Alignment.Center) {
            if (t.icon != null) {
                Icon(t.icon, contentDescription = null, tint = tint, modifier = Modifier.size(26.dp))
            } else {
                Text(t.glyph ?: "", color = tint, fontWeight = FontWeight.SemiBold, fontSize = 16.sp)
            }
        }
        Text(
            t.label,
            color = Color.White.copy(alpha = 0.92f),
            style = MaterialTheme.typography.labelMedium,
            textAlign = TextAlign.Center,
            maxLines = 1,
            modifier = Modifier.padding(top = 6.dp)
        )
    }
}
