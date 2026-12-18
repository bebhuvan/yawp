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
 * White and neutral greys with one colour, coral, which only ever means a voice is being
 * heard (DECISIONS.md D38). Matches `linux/src/ui/style.css` and `dark.css`. No blue.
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
    val heard: Color,
    val heardEdge: Color,
    val heardDim: Color,
    val tray: Color,
    val key: Color,
    val halo: Color,
    val settledOld: Color,
    val settledMid: Color,
    /** The newest spoken words on the heard page: coral deep enough for 3:1 on [heard]. */
    val heardVoice: Color,
    val capsuleBg: Color,
    val capsuleFg: Color,
    val capsuleVoice: Color,
    val capsuleDim: Color,
    val capsuleBad: Color,
)

val LightYawpColors = YawpColors(
    isDark = false,
    paper = Color(0xFFFFFFFF),
    ink = Color(0xFF111111),
    dim = Color(0xFF6B6B6B),
    line = Color(0xFFE8E8E8),
    field = Color(0xFFF4F4F4),
    hover = Color(0xFFF7F7F7),
    coralText = Color(0xFFB3452D),
    coral = Color(0xFFEC6A4C),
    matchHighlight = Color(0xFFFFE6DC),
    heard = Color(0xFFFFF1EB),
    heardEdge = Color(0xFFF2D2C4),
    heardDim = Color(0xFF6B5A54),
    tray = Color(0xFFF2F2F2),
    key = Color(0xFFFFFFFF),
    halo = Color(0xFFF0F0F0),
    settledOld = Color(0xFF5E3A30),
    settledMid = Color(0xFFA84C37),
    heardVoice = Color(0xFFDD5B3A),
    capsuleBg = Color(0xFF141414),
    capsuleFg = Color(0xFFF2F2F2),
    capsuleVoice = Color(0xFFFF8A6B),
    capsuleDim = Color(0xFFA0A0A0),
    capsuleBad = Color(0xFFFFB29C),
)

val DarkYawpColors = YawpColors(
    isDark = true,
    paper = Color(0xFF0E0E0E),
    ink = Color(0xFFF2F2F2),
    dim = Color(0xFF999999),
    line = Color(0xFF262626),
    field = Color(0xFF1A1A1A),
    hover = Color(0xFF151515),
    coralText = Color(0xFFFF8A6B),
    coral = Color(0xFFFF8A6B),
    matchHighlight = Color(0xFF4D2A20),
    heard = Color(0xFF1C1310),
    heardEdge = Color(0xFF3A2520),
    heardDim = Color(0xFFB8A29A),
    tray = Color(0xFF161616),
    key = Color(0xFF262626),
    halo = Color(0xFF1F1F1F),
    settledOld = Color(0xFFEBD9D1),
    settledMid = Color(0xFFF2B49F),
    heardVoice = Color(0xFFFF8A6B),
    capsuleBg = Color(0xFF1C1C1C),
    capsuleFg = Color(0xFFF2F2F2),
    capsuleVoice = Color(0xFFFF8A6B),
    capsuleDim = Color(0xFFA0A0A0),
    capsuleBad = Color(0xFFFFB29C),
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
