package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.data.InstallPhase
import io.github.bebhuvan.yawp.engine.DownloadProgress
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.components.YawpPageHeader
import io.github.bebhuvan.yawp.ui.components.YawpInkButton
import io.github.bebhuvan.yawp.ui.components.YawpSoftButton
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.AlbertSans
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import kotlin.math.ceil

@Composable
fun ModelsScreen(
    state: YawpUiState,
    onBack: () -> Unit,
    onSelectModel: (String) -> Unit,
    onDownloadModel: (String) -> Unit,
    onCancelDownload: (String) -> Unit,
    onDiscardDownload: (String) -> Unit,
    onRemoveModel: (String) -> Unit,
    onImportFolder: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    val running = state.downloads.keys.firstOrNull()?.let(ModelCatalog::displayTitle)

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(bottom = 40.dp),
            ) {
                YawpPageHeader(
                    title = "Speech models",
                    onBack = onBack,
                    intro = "They run on this phone, and your voice never leaves it. Each download is checked against its known fingerprint before use.",
                )
                Spacer(Modifier.height(18.dp))

                for (model in ModelCatalog.MODELS) {
                    val installed = model.name in state.installedModels
                    val selected = installed && state.settings.model == model.name
                    val download = state.downloads[model.name]
                    val error = state.installErrors[model.name]
                    val assetBytes = ModelCatalog.asset(model.name)?.bytes ?: 0L
                    val installedSize = state.modelSizes[model.name] ?: 0L

                    CuratedModelRow(
                        title = model.title,
                        summary = model.summary,
                        recommended = model.isRecommended,
                        installed = installed,
                        selected = selected,
                        download = download,
                        waitsFor = if (model.name in state.waitingDownloads) running ?: "the download before it" else null,
                        arrivedBytes = state.arrivedBytes[model.name] ?: 0L,
                        totalBytes = assetBytes,
                        error = if (!installed && download == null) error else null,
                        sizeText = if (installed) Formatters.size(installedSize) else Formatters.size(assetBytes),
                        onSelect = { if (installed) onSelectModel(model.name) },
                        onDownload = { onDownloadModel(model.name) },
                        onCancel = { onCancelDownload(model.name) },
                        onDiscard = { onDiscardDownload(model.name) },
                        onRemove = { onRemoveModel(model.name) },
                    )
                }

                Spacer(Modifier.height(28.dp))

                YawpSectionTitle("Your own models", modifier = Modifier.padding(horizontal = 24.dp))
                Text(
                    text = "Import a sherpa-onnx model folder: Indian languages with IndicConformer or Indic-Transcribe, or Whisper, Moonshine, SenseVoice and others. " +
                        "Besides the model's own files (tokens.txt, encoder.int8.onnx and so on) it needs a text file named \"kind\" holding one word: " +
                        "parakeet, nemo_ctc, canary, cohere_transcribe, whisper, moonshine, sense_voice or qwen3_asr.",
                    fontSize = 14.sp,
                    lineHeight = 21.sp,
                    color = colors.dim,
                    modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 6.dp),
                )
                Spacer(Modifier.height(14.dp))
                YawpSoftButton(
                    text = "Import a folder",
                    leadingIconRes = R.drawable.ic_folder,
                    onClick = onImportFolder,
                    modifier = Modifier.padding(horizontal = 24.dp),
                )

                if (state.customModels.isNotEmpty()) {
                    Spacer(Modifier.height(16.dp))
                    for (custom in state.customModels) {
                        val selected = state.settings.model == custom.name
                        val sizeText = Formatters.size(state.modelSizes[custom.name] ?: 0L)
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .selectable(selected = selected, role = Role.RadioButton) { onSelectModel(custom.name) }
                                .padding(horizontal = 24.dp, vertical = 13.dp),
                        ) {
                            RadioMark(selected = selected, enabled = true)
                            Spacer(Modifier.width(12.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Text(custom.name, fontSize = 16.sp, color = colors.ink)
                                Text(
                                    text = "Custom · ${custom.family}",
                                    fontSize = 12.5.sp,
                                    color = colors.dim,
                                )
                            }
                            Text(
                                text = sizeText,
                                style = TextStyle(
                                    fontFamily = AlbertSans,
                                    fontSize = 12.5.sp,
                                    color = colors.dim,
                                    fontFeatureSettings = "tnum",
                                ),
                            )
                            Spacer(Modifier.width(4.dp))
                            YawpToolIconButton(
                                iconRes = R.drawable.ic_delete,
                                description = "Remove ${custom.name}",
                                enabled = !selected,
                                onClick = { onRemoveModel(custom.name) },
                            )
                        }
                    }
                }

                Spacer(Modifier.height(28.dp))
            }
        }
    }
}

/** How far a download is, in the words `linux/src/ui/preferences.rs` uses. */
internal fun downloadingText(done: Long, total: Long, secondsLeft: Double?): String {
    val amount = "${Formatters.size(done)} of ${Formatters.size(total)}"
    return if (secondsLeft == null) amount else "$amount · ${about(secondsLeft)} left"
}

/** A time to wait, no more exact than the guess it is. */
private fun about(seconds: Double): String {
    val minutes = ceil(seconds / 60.0).toLong()
    return when {
        minutes < 2L -> "under a minute"
        minutes < 60L -> "about $minutes min"
        minutes < 1440L -> "about ${minutes / 60L} h ${minutes % 60L} min"
        else -> "more than a day"
    }
}

@Composable
private fun CuratedModelRow(
    title: String,
    summary: String,
    recommended: Boolean,
    installed: Boolean,
    selected: Boolean,
    download: DownloadProgress?,
    waitsFor: String?,
    arrivedBytes: Long,
    totalBytes: Long,
    error: String?,
    sizeText: String,
    onSelect: () -> Unit,
    onDownload: () -> Unit,
    onCancel: () -> Unit,
    onDiscard: () -> Unit,
    onRemove: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .selectable(selected = selected, enabled = installed, role = Role.RadioButton, onClick = onSelect)
            .padding(horizontal = 24.dp, vertical = 14.dp),
    ) {
        RadioMark(selected = selected, enabled = installed)
        Spacer(Modifier.width(12.dp))
        Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
            Text(
                text = title,
                fontSize = 16.sp,
                color = colors.ink,
            )
            Spacer(Modifier.height(2.dp))
            val stopped = !installed && download == null && waitsFor == null && arrivedBytes > 0L
            val soFar = "Stopped at ${Formatters.size(arrivedBytes)} of ${Formatters.size(totalBytes)}"
            if (error != null) {
                Text(
                    text = if (stopped) "$soFar. $error" else "Download failed. $error",
                    fontSize = 13.5.sp,
                    lineHeight = 19.sp,
                    color = colors.warn,
                )
            } else {
                Text(
                    text = when {
                        waitsFor != null -> "Next, after $waitsFor"
                        stopped -> soFar
                        else -> summary
                    },
                    fontSize = 13.5.sp,
                    lineHeight = 19.sp,
                    color = colors.dim,
                )
            }
            if (download != null) {
                val pct = (download.fraction * 100f).toInt().coerceIn(0, 100)
                val statusLabel = when (download.phase) {
                    InstallPhase.DOWNLOADING ->
                        downloadingText(download.doneBytes, download.totalBytes, download.secondsLeft)
                    InstallPhase.VERIFYING -> "Checking fingerprint · $pct%"
                    InstallPhase.UNPACKING -> "Unpacking · $pct%"
                }
                Spacer(Modifier.height(8.dp))
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(3.dp)
                        .clip(RoundedCornerShape(2.dp))
                        .background(colors.line),
                ) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth(download.fraction)
                            .fillMaxHeight()
                            .background(colors.ink),
                    )
                }
                Spacer(Modifier.height(4.dp))
                Text(
                    text = statusLabel,
                    fontSize = 12.sp,
                    color = colors.dim,
                )
            }
        }

        when {
            download != null || waitsFor != null -> {
                YawpToolIconButton(
                    iconRes = R.drawable.ic_close,
                    description = "Stop downloading $title. What has arrived is kept",
                    onClick = onCancel,
                )
            }

            installed -> {
                Text(
                    text = sizeText,
                    style = TextStyle(
                        fontFamily = AlbertSans,
                        fontSize = 12.5.sp,
                        color = colors.dim,
                        fontFeatureSettings = "tnum",
                    ),
                )
                Spacer(Modifier.width(4.dp))
                YawpToolIconButton(
                    iconRes = R.drawable.ic_delete,
                    description = "Remove $title",
                    enabled = !selected,
                    onClick = onRemove,
                )
            }

            arrivedBytes > 0L -> {
                YawpSoftButton(text = "Resume", onClick = onDownload)
                Spacer(Modifier.width(4.dp))
                YawpToolIconButton(
                    iconRes = R.drawable.ic_delete,
                    description = "Delete the unfinished download of $title",
                    onClick = onDiscard,
                )
            }

            recommended -> {
                YawpInkButton(
                    text = sizeText,
                    leadingIconRes = R.drawable.ic_download,
                    onClick = onDownload,
                )
            }

            else -> {
                YawpSoftButton(
                    text = sizeText,
                    leadingIconRes = R.drawable.ic_download,
                    onClick = onDownload,
                )
            }
        }
    }
}
