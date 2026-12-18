package io.github.bebhuvan.yawp.ui.components

import androidx.compose.foundation.layout.offset
import androidx.compose.runtime.getValue
import androidx.compose.foundation.selection.toggleable
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.draw.drawBehind
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily

val YawpButtonShape = RoundedCornerShape(12.dp)

/** Buttons are pills (DECISIONS.md D38). */
val YawpPillShape = RoundedCornerShape(percent = 50)

@Composable
fun YawpHairline(modifier: Modifier = Modifier) {
    val colors = LocalYawpColors.current
    HorizontalDivider(
        modifier = modifier,
        thickness = 1.dp,
        color = colors.line,
    )
}

/**
 * Primary action button: solid ink, 12 dp corners, 46 dp tall (DECISIONS.md D38).
 */
@Composable
fun YawpInkButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    leadingIconRes: Int? = null,
) {
    val colors = LocalYawpColors.current
    Button(
        onClick = onClick,
        enabled = enabled,
        shape = YawpPillShape,
        colors = ButtonDefaults.buttonColors(
            containerColor = colors.ink,
            contentColor = colors.paper,
            disabledContainerColor = colors.line,
            disabledContentColor = colors.dim,
        ),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 10.dp),
        modifier = modifier.defaultMinSize(minHeight = 44.dp),
    ) {
        ButtonContent(text = text, fontSize = 15.sp, leadingIconRes = leadingIconRes)
    }
}

/**
 * Secondary button: a soft grey pill with ink text (DECISIONS.md D38).
 */
@Composable
fun YawpSoftButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    destructive: Boolean = false,
    leadingIconRes: Int? = null,
) {
    val colors = LocalYawpColors.current
    Button(
        onClick = onClick,
        enabled = enabled,
        shape = YawpPillShape,
        colors = ButtonDefaults.buttonColors(
            containerColor = colors.field,
            contentColor = if (destructive) colors.coralText else colors.ink,
            disabledContainerColor = colors.field,
            disabledContentColor = colors.dim,
        ),
        elevation = null,
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 10.dp),
        modifier = modifier.defaultMinSize(minHeight = 44.dp),
    ) {
        ButtonContent(text = text, fontSize = 15.sp, leadingIconRes = leadingIconRes)
    }
}

/**
 * A small action in words alone, underlined with a hairline (DECISIONS.md D38).
 */
@Composable
fun YawpTextButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    color: Color = LocalYawpColors.current.ink,
    fontSize: androidx.compose.ui.unit.TextUnit = 14.sp,
) {
    val colors = LocalYawpColors.current
    Text(
        text = text,
        color = color,
        fontSize = fontSize,
        fontWeight = FontWeight.Medium,
        // Shifted back by its padding, so the word lines up with the text around it.
        modifier = modifier
            .offset(x = (-6).dp)
            .clip(YawpButtonShape)
            .clickable(onClick = onClick)
            .padding(horizontal = 6.dp, vertical = 10.dp)
            .drawBehind {
                val y = size.height - 7.dp.toPx()
                drawLine(colors.line, Offset(0f, y), Offset(size.width, y), 1.dp.toPx())
            },
    )
}

@Composable
private fun ButtonContent(
    text: String,
    fontSize: androidx.compose.ui.unit.TextUnit,
    leadingIconRes: Int?,
) {
    if (leadingIconRes != null) {
        Icon(
            painter = painterResource(leadingIconRes),
            contentDescription = null,
            modifier = Modifier.size(16.dp),
        )
        androidx.compose.foundation.layout.Spacer(Modifier.size(8.dp))
    }
    Text(
        text = text,
        fontSize = fontSize,
        fontWeight = FontWeight.Medium,
    )
}

@Composable
fun YawpToolIconButton(
    iconRes: Int,
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color? = null,
    activeBackground: Boolean = false,
    enabled: Boolean = true,
) {
    val colors = LocalYawpColors.current
    val bg = if (activeBackground) colors.field else Color.Transparent
    val iconTint = tint ?: if (enabled) colors.dim else colors.dim.copy(alpha = 0.4f)
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .size(36.dp)
            .clip(YawpButtonShape)
            .background(bg)
            .clickable(enabled = enabled, onClick = onClick)
            .semantics { contentDescription = description },
    ) {
        Icon(
            painter = painterResource(iconRes),
            contentDescription = description,
            tint = iconTint,
            modifier = Modifier.size(19.dp),
        )
    }
}

/** A small, quiet switch (DECISIONS.md D42): ink when on, a light line when off. */
@Composable
fun YawpSwitch(
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    val travel by androidx.compose.animation.core.animateDpAsState(
        targetValue = if (checked) 16.dp else 0.dp,
        label = "switchThumb",
    )
    val track by androidx.compose.animation.animateColorAsState(
        targetValue = if (checked) colors.ink else colors.line,
        label = "switchTrack",
    )
    Box(
        modifier = modifier
            .size(width = 40.dp, height = 24.dp)
            .clip(YawpPillShape)
            .background(track)
            .toggleable(value = checked, role = androidx.compose.ui.semantics.Role.Switch, onValueChange = onCheckedChange)
            .padding(3.dp),
    ) {
        Box(
            modifier = Modifier
                .padding(start = travel)
                .size(18.dp)
                .clip(androidx.compose.foundation.shape.CircleShape)
                .background(if (checked) colors.paper else Color.White),
        )
    }
}

/** A group's name, in small capitals like the days in the list (DECISIONS.md D42). */
@Composable
fun YawpSectionTitle(
    title: String,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    Text(
        text = title.uppercase(),
        fontSize = 12.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = 0.8.sp,
        color = colors.dim,
        modifier = modifier,
    )
}

@Composable
fun YawpToastPill(
    message: String,
    modifier: Modifier = Modifier,
    actionLabel: String? = null,
    onAction: (() -> Unit)? = null,
) {
    val colors = LocalYawpColors.current
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .background(colors.ink)
            .padding(start = 16.dp, end = if (actionLabel != null) 8.dp else 16.dp, top = 8.dp, bottom = 8.dp)
            .defaultMinSize(minHeight = 36.dp),
    ) {
        Text(
            text = message,
            color = colors.paper,
            fontSize = 14.sp,
            fontWeight = FontWeight.Medium,
            modifier = Modifier.weight(1f, fill = false),
        )
        if (actionLabel != null && onAction != null) {
            TextButton(
                onClick = onAction,
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 4.dp),
            ) {
                Text(
                    text = actionLabel,
                    color = colors.coral,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
    }
}

@Composable
fun YawpConfirmDialog(
    title: String,
    body: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    destructive: Boolean = false,
) {
    val colors = LocalYawpColors.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = if (colors.isDark) Color(0xFF181715) else colors.paper,
        titleContentColor = colors.ink,
        textContentColor = colors.dim,
        title = {
            Text(
                text = title,
                fontFamily = NewsreaderFontFamily,
                fontSize = 22.sp,
                color = colors.ink,
            )
        },
        text = {
            Text(
                text = body,
                fontSize = 14.sp,
                lineHeight = 20.sp,
                color = colors.dim,
            )
        },
        confirmButton = {
            if (destructive) {
                YawpSoftButton(text = confirmLabel, onClick = onConfirm, destructive = true)
            } else {
                YawpInkButton(text = confirmLabel, onClick = onConfirm)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("Cancel", color = colors.dim, fontWeight = FontWeight.SemiBold)
            }
        },
    )
}
