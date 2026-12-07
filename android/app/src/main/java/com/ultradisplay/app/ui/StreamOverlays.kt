package com.ultradisplay.app.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Redo
import androidx.compose.material.icons.automirrored.rounded.Undo
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ErrorOutline
import androidx.compose.material.icons.rounded.FitScreen
import androidx.compose.material.icons.rounded.Mouse
import androidx.compose.material.icons.rounded.NearMe
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.TouchApp
import androidx.compose.material.icons.rounded.ZoomIn
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.ultradisplay.app.input.InputController
import com.ultradisplay.app.ui.theme.Brand
import com.ultradisplay.app.ui.theme.ThemeChoice
import com.ultradisplay.app.ui.theme.UltraDisplayTheme

/** What covers the stream: nothing, a "Connecting…" card, or an error card. */
sealed interface OverlayState {
    data object None : OverlayState
    data class Connecting(val hostName: String, val secondScreen: Boolean) : OverlayState
    data class Error(val message: String, val details: String?, val extendFailed: Boolean) : OverlayState
}

class StreamUiState {
    val overlay = mutableStateOf<OverlayState>(OverlayState.None)
    val showHud = mutableStateOf(false)
    val zoomed = mutableStateOf(false)
    val touchMode = mutableStateOf(InputController.TouchInputMode.DIRECT)
    val menuOpen = mutableStateOf(false)
    /** The menu was opened from the toolbar's Shortcuts button: show only the shortcuts page. */
    val menuKeysOnly = mutableStateOf(false)
    /** Toolbar style: the bar is tucked into a small tab at the edge. */
    val toolbarTucked = mutableStateOf(false)
    /** One-time tip on the connecting card (e.g. Wi-Fi + 120 Hz). */
    val connectHint = mutableStateOf<String?>(null)
}

class StreamOverlayActions(
    val onRetry: () -> Unit,
    val onUseMirror: () -> Unit,
    val onChooseAnotherPc: () -> Unit,
)

/** Splits "Headline\n\nDetails: raw" (see friendlyNetworkError) into the two parts. */
internal fun splitDetails(msg: String): Pair<String, String?> {
    val idx = msg.indexOf("\n\nDetails: ")
    return if (idx < 0) msg to null else msg.substring(0, idx) to msg.substring(idx + "\n\nDetails: ".length)
}

/** Full-screen card shown while connecting, or after the connection fails. */
@Composable
fun StreamOverlay(ui: StreamUiState, actions: StreamOverlayActions) {
    UltraDisplayTheme(ThemeChoice.DARK) {
        Box(
            Modifier
                .fillMaxSize()
                .background(Brand.Navy.copy(alpha = 0.92f)),
            contentAlignment = Alignment.Center
        ) {
            when (val s = ui.overlay.value) {
                is OverlayState.None -> Unit
                is OverlayState.Connecting -> ConnectingCard(s, ui.connectHint.value, actions.onChooseAnotherPc)
                is OverlayState.Error -> ErrorCard(s, actions)
            }
        }
    }
}

@Composable
private fun ConnectingCard(s: OverlayState.Connecting, hint: String?, onCancel: () -> Unit) {
    Column(
        Modifier.widthIn(max = 420.dp).padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        Box(contentAlignment = Alignment.Center) {
            CircularProgressIndicator(modifier = Modifier.size(84.dp), strokeWidth = 3.dp, color = Brand.Cyan)
            BrandMark(56.dp)
        }
        Text(
            "Connecting to ${s.hostName}…",
            style = MaterialTheme.typography.titleLarge,
            color = MaterialTheme.colorScheme.onSurface,
            textAlign = TextAlign.Center
        )
        Text(
            if (s.secondScreen) {
                "Setting up a second screen on the PC. This can take a few seconds."
            } else {
                "Starting the picture from the PC."
            },
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center
        )
        if (hint != null) {
            Surface(shape = RoundedCornerShape(12.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh) {
                Text(
                    hint,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurface,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(horizontal = 14.dp, vertical = 10.dp)
                )
            }
        }
        TextButton(onClick = onCancel, modifier = Modifier.heightIn(min = 48.dp)) { Text("Cancel") }
    }
}

@Composable
private fun ErrorCard(s: OverlayState.Error, actions: StreamOverlayActions) {
    var showDetails by remember(s) { mutableStateOf(false) }
    Surface(
        shape = RoundedCornerShape(24.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
        modifier = Modifier.widthIn(max = 520.dp).padding(24.dp)
    ) {
        Column(
            Modifier.padding(24.dp).verticalScroll(rememberScrollState()),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            Icon(
                Icons.Rounded.ErrorOutline,
                contentDescription = null,
                tint = MaterialTheme.colorScheme.error,
                modifier = Modifier.size(32.dp)
            )
            Text(
                if (s.extendFailed) "Second screen isn't available" else "Couldn't connect",
                style = MaterialTheme.typography.titleLarge
            )
            Text(s.message, style = MaterialTheme.typography.bodyLarge)
            if (s.extendFailed) {
                Text(
                    "Mirror works on every PC: it shows the same picture as the PC screen.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            if (s.details != null) {
                TextButton(onClick = { showDetails = !showDetails }, modifier = Modifier.heightIn(min = 40.dp)) {
                    Text(if (showDetails) "Hide details" else "Show details")
                }
                if (showDetails) {
                    Surface(shape = RoundedCornerShape(10.dp), color = MaterialTheme.colorScheme.surfaceContainerHighest) {
                        Text(
                            s.details,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(10.dp).fillMaxWidth()
                        )
                    }
                }
            }
            Spacer(Modifier.height(4.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
                OutlinedButton(
                    onClick = actions.onChooseAnotherPc,
                    modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                ) { Text("Choose another PC") }
                Button(
                    onClick = if (s.extendFailed) actions.onUseMirror else actions.onRetry,
                    modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                ) { Text(if (s.extendFailed) "Use Mirror" else "Try again") }
            }
            Spacer(Modifier.width(1.dp))
        }
    }
}
