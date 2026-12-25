package io.github.bebhuvan.yawp.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

// The settings language (DECISIONS.md D42, D55): a page is named once, large; a row is the thing you tap, saying what it is
// set to now; no rules between rows and no button at the end of every line.

/** Back, then the page's name. Nothing is named twice. */
@Composable
fun YawpPageHeader(
    title: String,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    intro: String? = null,
    action: (@Composable () -> Unit)? = null,
) {
    val colors = LocalYawpColors.current
    Column(modifier = modifier.fillMaxWidth()) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .fillMaxWidth()
                .height(56.dp)
                .padding(start = 12.dp, end = 16.dp),
        ) {
            YawpToolIconButton(
                iconRes = R.drawable.ic_arrow_back,
                description = "Back",
                tint = colors.ink,
                onClick = onBack,
            )
            Spacer(Modifier.weight(1f))
            if (action != null) action()
        }
        Text(
            text = title,
            fontSize = 40.sp,
            lineHeight = 44.sp,
            fontWeight = FontWeight.Medium,
            letterSpacing = (-0.045).em,
            color = colors.ink,
            modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 4.dp),
        )
        if (intro != null) {
            Text(
                text = intro,
                fontSize = 14.sp,
                lineHeight = 21.sp,
                color = colors.dim,
                modifier = Modifier
                    .widthIn(max = 560.dp)
                    .padding(start = 24.dp, end = 24.dp, top = 10.dp),
            )
        }
    }
}

/** A row that opens something: its name, what it is set to or how to use it, and a chevron. */
@Composable
fun YawpLinkRow(
    title: String,
    value: String?,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    valueColor: Color? = null,
    destructive: Boolean = false,
    chevron: Boolean = true,
) {
    val colors = LocalYawpColors.current
    SettingRowFrame(onClick = onClick, modifier = modifier) {
        RowText(
            title = title,
            detail = value,
            titleColor = if (destructive) colors.warn else colors.ink,
            detailColor = valueColor ?: colors.dim,
            modifier = Modifier.weight(1f),
        )
        if (chevron) {
            Icon(
                painter = painterResource(R.drawable.ic_chevron_right),
                contentDescription = null,
                tint = colors.dim,
                modifier = Modifier.size(18.dp),
            )
        }
    }
}

/** A row that turns something on or off; the whole row is the switch. */
@Composable
fun YawpSwitchRow(
    title: String,
    detail: String?,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    detailColor: Color? = null,
) {
    val colors = LocalYawpColors.current
    val toggle = Modifier.toggleable(value = checked, role = Role.Switch, onValueChange = onCheckedChange)
    SettingRowFrame(onClick = null, modifier = modifier.then(toggle)) {
        RowText(
            title = title,
            detail = detail,
            titleColor = colors.ink,
            detailColor = detailColor ?: colors.dim,
            modifier = Modifier.weight(1f),
        )
        YawpSwitch(checked = checked)
    }
}

/** A number nudged up or down, shown between quiet minus and plus. */
@Composable
fun YawpStepperRow(
    title: String,
    detail: String?,
    valueLabel: String,
    canDecrease: Boolean,
    canIncrease: Boolean,
    onDecrease: () -> Unit,
    onIncrease: () -> Unit,
) {
    val colors = LocalYawpColors.current
    SettingRowFrame(onClick = null) {
        RowText(title, detail, colors.ink, colors.dim, Modifier.weight(1f))
        StepButton("−", canDecrease, "$title, less", onDecrease)
        Text(
            text = valueLabel,
            style = TextStyle(fontFamily = AlbertSans, fontSize = 15.sp, fontWeight = FontWeight.Medium, color = colors.ink, fontFeatureSettings = "tnum"),
            textAlign = TextAlign.Center,
            modifier = Modifier
                .widthIn(min = 44.dp)
                .padding(horizontal = 4.dp)
                .semantics { liveRegion = LiveRegionMode.Polite },
        )
        StepButton("+", canIncrease, "$title, more", onIncrease)
    }
}

/** One of a few choices, as pills: the chosen one is yellow and heavier. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun <T> YawpChoiceRow(
    title: String,
    detail: String?,
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
) {
    val colors = LocalYawpColors.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 24.dp, vertical = 12.dp),
    ) {
        RowText(title, detail, colors.ink, colors.dim, Modifier)
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(top = 12.dp),
        ) {
            for ((value, label) in options) {
                val active = value == selected
                Text(
                    text = label,
                    fontSize = 14.sp,
                    fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                    color = if (active) colors.onSun else colors.ink,
                    modifier = Modifier
                        .clip(YawpPillShape)
                        .background(if (active) colors.sun else colors.field)
                        .selectable(selected = active, role = Role.RadioButton) { onSelect(value) }
                        .padding(horizontal = 14.dp, vertical = 8.dp),
                )
            }
        }
    }
}

@Composable
private fun SettingRowFrame(
    onClick: (() -> Unit)?,
    modifier: Modifier = Modifier,
    content: @Composable androidx.compose.foundation.layout.RowScope.() -> Unit,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(role = Role.Button, onClick = onClick) else Modifier)
            .padding(horizontal = 24.dp, vertical = 13.dp),
        content = content,
    )
}

@Composable
private fun RowText(
    title: String,
    detail: String?,
    titleColor: Color,
    detailColor: Color,
    modifier: Modifier,
) {
    Column(modifier = modifier.padding(end = 14.dp)) {
        Text(title, fontSize = 16.sp, color = titleColor)
        if (!detail.isNullOrBlank()) {
            Text(
                text = detail,
                fontSize = 13.5.sp,
                lineHeight = 19.sp,
                color = detailColor,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
    }
}

@Composable
private fun StepButton(label: String, enabled: Boolean, description: String, onClick: () -> Unit) {
    val colors = LocalYawpColors.current
    Box(
        contentAlignment = Alignment.Center,
        modifier = Modifier
            .size(34.dp)
            .alpha(if (enabled) 1f else 0.35f)
            .clip(YawpPillShape)
            .background(colors.field)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = description },
    ) {
        Text(text = label, fontSize = 17.sp, fontWeight = FontWeight.Medium, color = colors.ink)
    }
}
