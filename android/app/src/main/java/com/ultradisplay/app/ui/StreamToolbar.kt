package com.ultradisplay.app.ui

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.ultradisplay.app.ui.theme.Brand
import com.ultradisplay.app.ui.theme.ThemeChoice
import com.ultradisplay.app.ui.theme.UltraDisplayTheme

private val BarFill = Color(0xFF1C1C1E).copy(alpha = 0.86f)

/**
 * "Toolbar" controls style: every stream button in a slim bar on one side of the screen, the same
 * buttons as the floating button's menu ([streamControls]). The handle at the top tucks it into a
 * small tab at the edge. Hosted in a wrap-content view, so only the bar itself takes touches.
 */
@Composable
fun StreamToolbar(
    ui: StreamUiState,
    actions: AssistiveActions,
    onRight: Boolean,
    onTuckedChange: (Boolean) -> Unit,
) {
    UltraDisplayTheme(ThemeChoice.DARK) {
        var confirmExit by remember { mutableStateOf(false) }
        // Chevrons point the way the bar will move.
        val tuckIcon = if (onRight) Icons.Rounded.ChevronRight else Icons.Rounded.ChevronLeft
        val openIcon = if (onRight) Icons.Rounded.ChevronLeft else Icons.Rounded.ChevronRight

        AnimatedContent(
            targetState = ui.toolbarTucked.value,
            transitionSpec = { fadeIn() togetherWith fadeOut() },
            label = "toolbar"
        ) { tucked ->
            if (tucked) {
                val tabShape: Shape = if (onRight) {
                    RoundedCornerShape(topStart = 14.dp, bottomStart = 14.dp)
                } else {
                    RoundedCornerShape(topEnd = 14.dp, bottomEnd = 14.dp)
                }
                Box(
                    Modifier
                        .width(28.dp)
                        .height(64.dp)
                        .background(BarFill, tabShape)
                        .semantics {
                            role = Role.Button
                            contentDescription = "Show the toolbar"
                        }
                        .clickable { onTuckedChange(false) },
                    contentAlignment = Alignment.Center
                ) {
                    Icon(openIcon, contentDescription = null, tint = Color.White, modifier = Modifier.size(22.dp))
                }
            } else {
                Column(
                    Modifier
                        .padding(horizontal = 8.dp)
                        .background(BarFill, RoundedCornerShape(24.dp))
                        .width(68.dp)
                        .verticalScroll(rememberScrollState())
                        .padding(vertical = 6.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(2.dp)
                ) {
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .height(32.dp)
                            .semantics {
                                role = Role.Button
                                contentDescription = "Tuck the toolbar away"
                            }
                            .clickable { onTuckedChange(true) },
                        contentAlignment = Alignment.Center
                    ) {
                        Icon(tuckIcon, contentDescription = null, tint = Color.White.copy(alpha = 0.7f), modifier = Modifier.size(22.dp))
                    }
                    streamControls(
                        ui, actions,
                        onShortcuts = { actions.onOpenShortcuts() },
                        onDisconnect = { confirmExit = true },
                        close = {}
                    ).forEach { BarButton(it) }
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
private fun BarButton(t: Tile) {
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
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {
                role = Role.Button
                contentDescription = t.description
            }
            .clickable(onClick = t.onClick)
            .padding(vertical = 4.dp)
    ) {
        Box(Modifier.size(44.dp).background(circle, CircleShape), contentAlignment = Alignment.Center) {
            if (t.icon != null) {
                Icon(t.icon, contentDescription = null, tint = tint, modifier = Modifier.size(22.dp))
            } else {
                Text(t.glyph ?: "", color = tint, fontSize = 13.sp)
            }
        }
        Text(
            t.label,
            color = Color.White.copy(alpha = 0.9f),
            style = MaterialTheme.typography.labelSmall,
            fontSize = 10.sp,
            textAlign = TextAlign.Center,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 3.dp, start = 2.dp, end = 2.dp)
        )
    }
}
