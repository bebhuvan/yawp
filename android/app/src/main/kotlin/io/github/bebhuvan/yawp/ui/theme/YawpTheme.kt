package io.github.bebhuvan.yawp.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.text.selection.LocalTextSelectionColors
import androidx.compose.foundation.text.selection.TextSelectionColors
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.data.Appearance

/**
 * White paper, warm ink and one yellow (DECISIONS.md D55). Yellow fills what is listening or
 * waiting to; on white it is too pale to carry meaning alone, so ink always goes with it. In the
 * dark the yellow moves from the page to the line, because a whole yellow screen would glare at
 * night. Matches `linux/src/ui/style.css` and `dark.css`.
 */
@Immutable
data class YawpColors(
    val isDark: Boolean,
    val paper: Color,
    val ink: Color,
    val dim: Color,
    val line: Color,
    val field: Color,
    /** Words that warn or ask for something: a dark yellow on white, a bright one in the dark. */
    val warn: Color,
    val matchHighlight: Color,
    /** The full page while a note records. */
    val heard: Color,
    /** The keyboard's big area, and the sheet on first run. */
    val zone: Color,
    /** The squiggle on [heard] and [zone]. */
    val voice: Color,
    /** Quieter words on [heard] and [zone]. */
    val heardDim: Color,
    /** The finish button, and what is drawn on it. */
    val finish: Color,
    val onFinish: Color,
    val tray: Color,
    val key: Color,
    val dialog: Color,
    val pill: Color,
    val pillEdge: Color,
    /** The darker edge that lets a yellow dot be seen on this paper. */
    val starEdge: Color,
) {
    /** The soft yellow, the same day and night, and the ink used on it. */
    val sun: Color get() = Color(0xFFFFE88F)
    val star: Color get() = Color(0xFFFFD04A)
    val onSun: Color get() = Color(0xFF1F1C15)

    /** On the floating pill, which is dark day and night. */
    val pillInk: Color get() = Color(0xFFF6F1E3)
    val pillDim: Color get() = Color(0xFFAAA393)
}

val LightYawpColors = YawpColors(
    isDark = false,
    paper = Color(0xFFFFFFFF),
    ink = Color(0xFF1F1C15),
    dim = Color(0xFF6B675D),
    line = Color(0xFFE8E8E8),
    field = Color(0xFFF4F4F4),
    warn = Color(0xFF7D5C00),
    matchHighlight = Color(0xFFFFE88F),
    heard = Color(0xFFFFE88F),
    zone = Color(0xFFFFE88F),
    voice = Color(0xFF1F1C15),
    heardDim = Color(0xFF5C5747),
    finish = Color(0xFF1F1C15),
    onFinish = Color(0xFFFFE88F),
    tray = Color(0xFFEEEEEE),
    key = Color(0xFFFFFFFF),
    dialog = Color(0xFFFFFFFF),
    pill = Color(0xFF1F1C15),
    pillEdge = Color(0x1FFFFFFF),
    starEdge = Color(0xFF96700A),
)

val DarkYawpColors = YawpColors(
    isDark = true,
    paper = Color(0xFF16140F),
    ink = Color(0xFFF6F1E3),
    dim = Color(0xFFAAA393),
    line = Color(0xFF35322A),
    field = Color(0xFF24211A),
    warn = Color(0xFFFFD04A),
    matchHighlight = Color(0xFF5A4A14),
    heard = Color(0xFF16140F),
    zone = Color(0xFF24211A),
    voice = Color(0xFFFFE88F),
    heardDim = Color(0xFFB8B1A0),
    finish = Color(0xFFFFE88F),
    onFinish = Color(0xFF1F1C15),
    tray = Color(0xFF16140F),
    key = Color(0xFF2E2B23),
    dialog = Color(0xFF1C1A14),
    pill = Color(0xFF24211A),
    pillEdge = Color(0x24FFFFFF),
    starEdge = Color(0xFFFFD04A),
)

val LocalYawpColors = staticCompositionLocalOf { LightYawpColors }

/** The one typeface, from a single file that holds every weight. */
@OptIn(ExperimentalTextApi::class)
val AlbertSans = FontFamily(
    listOf(FontWeight.Normal, FontWeight.Medium, FontWeight.SemiBold, FontWeight.Bold).map {
        Font(
            R.font.albert_sans,
            weight = it,
            variationSettings = FontVariation.Settings(FontVariation.weight(it.weight)),
        )
    },
)

/** Material's text styles in [AlbertSans], so nothing falls back to the phone's own font. */
private val YawpTypography = Typography().run {
    fun TextStyle.ours() = copy(fontFamily = AlbertSans, letterSpacing = 0.sp)
    copy(
        displayLarge = displayLarge.ours(),
        displayMedium = displayMedium.ours(),
        displaySmall = displaySmall.ours(),
        headlineLarge = headlineLarge.ours(),
        headlineMedium = headlineMedium.ours(),
        headlineSmall = headlineSmall.ours(),
        titleLarge = titleLarge.ours(),
        titleMedium = titleMedium.ours(),
        titleSmall = titleSmall.ours(),
        bodyLarge = bodyLarge.ours(),
        bodyMedium = bodyMedium.ours(),
        bodySmall = bodySmall.ours(),
        labelLarge = labelLarge.ours(),
        labelMedium = labelMedium.ours(),
        labelSmall = labelSmall.ours(),
    )
}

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
            tertiary = palette.warn,
            onTertiary = palette.paper,
            background = palette.paper,
            onBackground = palette.ink,
            surface = palette.paper,
            onSurface = palette.ink,
            surfaceVariant = palette.field,
            onSurfaceVariant = palette.dim,
            outline = palette.line,
            error = palette.warn,
            onError = palette.paper,
        )
    } else {
        lightColorScheme(
            primary = palette.ink,
            onPrimary = palette.paper,
            secondary = palette.field,
            onSecondary = palette.ink,
            tertiary = palette.warn,
            onTertiary = palette.paper,
            background = palette.paper,
            onBackground = palette.ink,
            surface = palette.paper,
            onSurface = palette.ink,
            surfaceVariant = palette.field,
            onSurfaceVariant = palette.dim,
            outline = palette.line,
            error = palette.warn,
            onError = palette.paper,
        )
    }

    val selectionColors = TextSelectionColors(
        handleColor = palette.warn,
        backgroundColor = palette.matchHighlight,
    )

    CompositionLocalProvider(
        LocalYawpColors provides palette,
        LocalTextSelectionColors provides selectionColors,
    ) {
        MaterialTheme(
            colorScheme = materialScheme,
            typography = YawpTypography,
            content = content,
        )
    }
}
