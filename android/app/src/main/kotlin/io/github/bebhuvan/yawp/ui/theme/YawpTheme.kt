package io.github.bebhuvan.yawp.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.data.Appearance

/**
 * Editorial ink-on-paper palette matching `linux/src/ui/style.css` and `dark.css`
 * (DECISIONS.md D27, D28, D32). Zero blue anywhere.
 */
@Immutable
data class YawpColors(
    val isDark: Boolean,
    val paper: Color,
    val ink: Color,
    val dim: Color,
    val line: Color,
    val field: Color,
    val hover: Color,
    val coralText: Color,
    val coral: Color,
    val matchHighlight: Color,
    val capsuleBg: Color,
    val capsuleFg: Color,
    val capsuleVoice: Color,
    val capsuleDim: Color,
    val capsuleBad: Color,
)

val LightYawpColors = YawpColors(
    isDark = false,
    paper = Color(0xFFFFFFFF),
    ink = Color(0xFF1B1A18),
    dim = Color(0xFF6B6760),
    line = Color(0xFFEBE9E5),
    field = Color(0xFFF5F4F1),
    hover = Color(0xFFF8F7F5),
    coralText = Color(0xFFB84A33),
    coral = Color(0xFFEC6A4C),
    matchHighlight = Color(0xFFFFE6DC),
    capsuleBg = Color(0xFF161514),
    capsuleFg = Color(0xFFF4F2EE),
    capsuleVoice = Color(0xFFFF8A6B),
    capsuleDim = Color(0xFFA39F97),
    capsuleBad = Color(0xFFFFA48A),
)

val DarkYawpColors = YawpColors(
    isDark = true,
    paper = Color(0xFF121110),
    ink = Color(0xFFECEBE7),
    dim = Color(0xFF9A968E),
    line = Color(0xFF262522),
    field = Color(0xFF1D1C1A),
    hover = Color(0xFF181715),
    coralText = Color(0xFFFF8A6B),
    coral = Color(0xFFFF8A6B),
    matchHighlight = Color(0xFF4D2A20),
    capsuleBg = Color(0xFF1C1B19),
    capsuleFg = Color(0xFFF4F2EE),
    capsuleVoice = Color(0xFFFF8A6B),
    capsuleDim = Color(0xFFA39F97),
    capsuleBad = Color(0xFFFFA48A),
)

val LocalYawpColors = staticCompositionLocalOf { LightYawpColors }

val NewsreaderFontFamily = FontFamily(
    Font(R.font.newsreader, FontWeight.Normal),
    Font(R.font.newsreader, FontWeight.Medium),
)

@Composable
fun YawpTheme(
    appearance: Appearance = Appearance.SYSTEM,
    content: @Composable () -> Unit,
) {
    val dark = when (appearance) {
        Appearance.SYSTEM -> isSystemInDarkTheme()
        Appearance.LIGHT -> false
        Appearance.DARK -> true
    }
    val palette = if (dark) DarkYawpColors else LightYawpColors

    val materialScheme = if (dark) {
        darkColorScheme(
            primary = palette.ink,
            onPrimary = palette.paper,
            secondary = palette.field,
            onSecondary = palette.ink,
            tertiary = palette.coralText,
            onTertiary = palette.paper,
            background = palette.paper,
            onBackground = palette.ink,
            surface = palette.paper,
            onSurface = palette.ink,
            surfaceVariant = palette.field,
            onSurfaceVariant = palette.dim,
            outline = palette.line,
            error = palette.coralText,
            onError = palette.paper,
        )
    } else {
        lightColorScheme(
            primary = palette.ink,
            onPrimary = palette.paper,
            secondary = palette.field,
            onSecondary = palette.ink,
            tertiary = palette.coralText,
            onTertiary = palette.paper,
            background = palette.paper,
            onBackground = palette.ink,
            surface = palette.paper,
            onSurface = palette.ink,
            surfaceVariant = palette.field,
            onSurfaceVariant = palette.dim,
            outline = palette.line,
            error = palette.coralText,
            onError = palette.paper,
        )
    }

    val selectionColors = TextSelectionColors(
        handleColor = palette.coral,
        backgroundColor = palette.matchHighlight,
    )

    CompositionLocalProvider(
        LocalYawpColors provides palette,
        LocalTextSelectionColors provides selectionColors,
    ) {
        MaterialTheme(
            colorScheme = materialScheme,
            content = content,
        )
    }
}
