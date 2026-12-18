package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.engine.DownloadProgress
import io.github.bebhuvan.yawp.engine.YawpUiState
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.components.YawpInkButton
import io.github.bebhuvan.yawp.ui.components.YawpSoftButton
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpToolIconButton
import io.github.bebhuvan.yawp.ui.theme.Formatters
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

@Composable
fun ModelsScreen(
    state: YawpUiState,
    onBack: () -> Unit,
    onSelectModel: (String) -> Unit,
    onDownloadModel: (String) -> Unit,
    onCancelDownload: (String) -> Unit,
    onRemoveModel: (String) -> Unit,
    onImportFolder: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    val anyDownloading = state.downloads.isNotEmpty()

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        SubpageTopBar(title = "Speech models", onBack = onBack)

        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 16.dp),
            ) {
                YawpSectionTitle("Speech models")
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "Everything runs on this device; nothing you say leaves it. Downloads are checked against a recorded SHA-256 fingerprint before use.",
                    fontSize = 13.sp,
                    lineHeight = 19.sp,
                    color = colors.dim,
                )
                Spacer(Modifier.height(14.dp))
                YawpHairline()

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
                        anyDownloading = anyDownloading,
                        error = if (!installed && download == null) error else null,
                        sizeText = if (installed) Formatters.size(installedSize) else Formatters.size(assetBytes),
                        onSelect = { if (installed) onSelectModel(model.name) },
                        onDownload = { onDownloadModel(model.name) },
                        onCancel = { onCancelDownload(model.name) },
                        onRemove = { onRemoveModel(model.name) },
                    )
                    YawpHairline()
                }

                Spacer(Modifier.height(28.dp))

                YawpSectionTitle("Custom & Indic models")
                Spacer(Modifier.height(4.dp))
                Text(
                    text = "Import any compatible sherpa-onnx directory (with a kind file naming parakeet, nemo_ctc for IndicConformer, canary for Indic-Transcribe, cohere_transcribe, whisper, moonshine, sense_voice, or qwen3_asr).",
                    fontSize = 13.sp,
                    lineHeight = 19.sp,
                    color = colors.dim,
                )
                Spacer(Modifier.height(12.dp))
                YawpSoftButton(
                    text = "Import model folder…",
                    leadingIconRes = R.drawable.ic_folder,
                    onClick = onImportFolder,
                )

                if (state.customModels.isNotEmpty()) {
                    Spacer(Modifier.height(16.dp))
                    YawpHairline()
                    for (custom in state.customModels) {
                        val selected = state.settings.model == custom.name
                        val sizeText = Formatters.size(state.modelSizes[custom.name] ?: 0L)
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier
                                .fillMaxWidth()
                                .clickable { onSelectModel(custom.name) }
                                .padding(vertical = 13.dp),
                        ) {
                            RadioMark(selected = selected, enabled = true)
                            Spacer(Modifier.width(12.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Text(custom.name, fontSize = 15.sp, color = colors.ink)
                                Text(
                                    text = "Custom · ${custom.family}",
                                    fontSize = 12.5.sp,
                                    color = colors.dim,
                                )
                            }
                            Text(
                                text = sizeText,
                                style = TextStyle(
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
                        YawpHairline()
                    }
                }

                Spacer(Modifier.height(28.dp))
            }
        }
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
    anyDownloading: Boolean,
    error: String?,
    sizeText: String,
    onSelect: () -> Unit,
    onDownload: () -> Unit,
    onCancel: () -> Unit,
    onRemove: () -> Unit,
) {
    val colors = LocalYawpColors.current
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = installed, onClick = onSelect)
            .padding(vertical = 14.dp),
    ) {
        RadioMark(selected = selected, enabled = installed)
        Spacer(Modifier.width(12.dp))
        Column(modifier = Modifier.weight(1f).padding(end = 10.dp)) {
            Text(
                text = title,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                color = colors.ink,
            )
            Spacer(Modifier.height(2.dp))
            if (error != null) {
                Text(
                    text = "Download failed. $error",
                    fontSize = 12.5.sp,
                    lineHeight = 18.sp,
                    color = colors.coralText,
                )
            } else {
                Text(
                    text = summary,
                    fontSize = 12.5.sp,
                    lineHeight = 18.sp,
                    color = colors.dim,
                )
            }
            if (download != null) {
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
            }
        }

        when {
            download != null -> {
                YawpToolIconButton(
                    iconRes = R.drawable.ic_close,
                    description = "Cancel download",
                    onClick = onCancel,
                )
            }

            installed -> {
                Text(
                    text = sizeText,
                    style = TextStyle(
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

            recommended -> {
                YawpInkButton(
                    text = sizeText,
                    leadingIconRes = R.drawable.ic_download,
                    enabled = !anyDownloading,
                    onClick = onDownload,
                )
            }

            else -> {
                YawpSoftButton(
                    text = sizeText,
                    leadingIconRes = R.drawable.ic_download,
                    enabled = !anyDownloading,
                    onClick = onDownload,
                )
            }
        }
    }
}
