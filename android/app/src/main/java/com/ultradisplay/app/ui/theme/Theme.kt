package com.ultradisplay.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

/** Brand colors from the "UD" monogram: cyan -> deep blue "U", silver "D", on deep navy. */
object Brand {
    val Cyan = Color(0xFF00C6FF)
    val Blue = Color(0xFF0A84FF)
    val DeepBlue = Color(0xFF0047E0)
    val Silver = Color(0xFFA9B8E0)
    val SilverLight = Color(0xFFE9EDF8)
    /** Legacy name: the old violet accent is now the logo's silver. */
    val Violet = Silver
    val Navy = Color(0xFF060A18)
    val gradient = Brush.linearGradient(listOf(Cyan, Blue, DeepBlue))
    val horizontalGradient = Brush.horizontalGradient(listOf(Cyan, Blue, Silver))
}

/** Status colors used for chips and banners (Material has no "success"/"warning"). */
data class StatusColors(val ok: Color, val okContainer: Color, val warn: Color, val warnContainer: Color)

private val DarkScheme = darkColorScheme(
    primary = Color(0xFF6CB4FF),
    onPrimary = Color(0xFF002A55),
    primaryContainer = Color(0xFF0B3C82),
    onPrimaryContainer = Color(0xFFD6E8FF),
    secondary = Brand.Cyan,
    onSecondary = Color(0xFF00222C),
    secondaryContainer = Color(0xFF0B3A4A),
    onSecondaryContainer = Color(0xFFBDEFFF),
    tertiary = Brand.Silver,
    onTertiary = Color(0xFF1A2440),
    tertiaryContainer = Color(0xFF2A3557),
    onTertiaryContainer = Brand.SilverLight,
    background = Brand.Navy,
    onBackground = Color(0xFFE8ECF7),
    surface = Brand.Navy,
    onSurface = Color(0xFFE8ECF7),
    surfaceVariant = Color(0xFF151E3B),
    onSurfaceVariant = Color(0xFF9AA5C4),
    surfaceContainerLowest = Color(0xFF04070F),
    surfaceContainerLow = Color(0xFF0C1226),
    surfaceContainer = Color(0xFF0F162E),
    surfaceContainerHigh = Color(0xFF151E3B),
    surfaceContainerHighest = Color(0xFF1B2647),
    outline = Color(0xFF34406A),
    outlineVariant = Color(0xFF202B4D),
    error = Color(0xFFFF8A8A),
    onError = Color(0xFF5C0010),
    errorContainer = Color(0xFF4A1420),
    onErrorContainer = Color(0xFFFFDADA),
)

private val LightScheme = lightColorScheme(
    primary = Brand.Blue,
    onPrimary = Color.White,
    primaryContainer = Color(0xFFD9EAFF),
    onPrimaryContainer = Color(0xFF001D3D),
    secondary = Color(0xFF00749A),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFCDF2FF),
    onSecondaryContainer = Color(0xFF002634),
    tertiary = Color(0xFF55658F),
    onTertiary = Color.White,
    tertiaryContainer = Brand.SilverLight,
    onTertiaryContainer = Color(0xFF1A2440),
    background = Color(0xFFF4F6FB),
    onBackground = Color(0xFF0E1430),
    surface = Color(0xFFF4F6FB),
    onSurface = Color(0xFF0E1430),
    surfaceVariant = Color(0xFFE6EAF5),
    onSurfaceVariant = Color(0xFF515B7A),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color.White,
    surfaceContainer = Color(0xFFEEF1F9),
    surfaceContainerHigh = Color(0xFFE8ECF6),
    surfaceContainerHighest = Color(0xFFE1E6F2),
    outline = Color(0xFFB7BFD6),
    outlineVariant = Color(0xFFDDE3F0),
    error = Color(0xFFC62828),
    onError = Color.White,
    errorContainer = Color(0xFFFDE7E7),
    onErrorContainer = Color(0xFF5C0010),
)

private val DarkStatus = StatusColors(
    ok = Color(0xFF34D399), okContainer = Color(0xFF0B2A24),
    warn = Color(0xFFFBBF24), warnContainer = Color(0xFF2E240A),
)
private val LightStatus = StatusColors(
    ok = Color(0xFF0F7F58), okContainer = Color(0xFFE3F7EE),
    warn = Color(0xFF9A5200), warnContainer = Color(0xFFFEF3DC),
)

private val AppTypography = Typography().let { t ->
    t.copy(
        headlineMedium = t.headlineMedium.copy(fontWeight = FontWeight.Bold),
        headlineSmall = t.headlineSmall.copy(fontWeight = FontWeight.Bold),
        titleLarge = t.titleLarge.copy(fontWeight = FontWeight.SemiBold),
        titleMedium = t.titleMedium.copy(fontWeight = FontWeight.SemiBold),
        labelLarge = t.labelLarge.copy(fontWeight = FontWeight.SemiBold),
        labelSmall = TextStyle(fontSize = 11.sp, fontWeight = FontWeight.SemiBold, letterSpacing = 0.6.sp),
    )
}

/** "system", "light" or "dark", as stored under [com.ultradisplay.app.ui.AppPrefs.KEY_THEME]. */
enum class ThemeChoice(val key: String, val label: String) {
    SYSTEM("system", "System"),
    LIGHT("light", "Light"),
    DARK("dark", "Dark");

    companion object {
        fun fromKey(key: String?): ThemeChoice = entries.firstOrNull { it.key == key } ?: SYSTEM
    }
}

private val LocalStatusColors = staticCompositionLocalOf { DarkStatus }

object UltraTheme {
    val status: StatusColors
        @Composable get() = LocalStatusColors.current
}

@Composable
fun isDarkFor(choice: ThemeChoice): Boolean = when (choice) {
    ThemeChoice.SYSTEM -> isSystemInDarkTheme()
    ThemeChoice.LIGHT -> false
    ThemeChoice.DARK -> true
}

@Composable
fun UltraDisplayTheme(choice: ThemeChoice = ThemeChoice.SYSTEM, content: @Composable () -> Unit) {
    val dark = isDarkFor(choice)
    CompositionLocalProvider(LocalStatusColors provides if (dark) DarkStatus else LightStatus) {
        MaterialTheme(
            colorScheme = if (dark) DarkScheme else LightScheme,
            typography = AppTypography,
            content = content,
        )
    }
}
