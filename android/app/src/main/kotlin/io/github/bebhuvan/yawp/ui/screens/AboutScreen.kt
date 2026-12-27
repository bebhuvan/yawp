package io.github.bebhuvan.yawp.ui.screens

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.BuildConfig
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.ui.components.YawpPageHeader
import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpTextButton
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors

@Composable
fun AboutScreen(
    onBack: () -> Unit,
    onOpenPrivacyPolicy: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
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
                YawpPageHeader(title = "About yawp", onBack = onBack)
                Column(modifier = Modifier.padding(horizontal = 24.dp)) {
                    Spacer(Modifier.height(18.dp))
                    Image(
                        painter = painterResource(R.drawable.ic_yawp_mark),
                        contentDescription = null,
                        colorFilter = ColorFilter.tint(colors.ink),
                        modifier = Modifier.size(72.dp),
                    )
                    Spacer(Modifier.height(18.dp))
                    Text(
                        text = "Private voice typing. Your voice is turned into text on this phone and never leaves it. Text goes to an AI provider only if you set one up and turn on Auto-clean or tap Polish. No account, no tracking.",
                        fontSize = 21.sp,
                        lineHeight = 29.sp,
                        color = colors.ink,
                    )
                    Text(
                        text = "Version ${BuildConfig.VERSION_NAME}",
                        fontSize = 13.5.sp,
                        color = colors.dim,
                        modifier = Modifier.padding(top = 12.dp),
                    )
                    YawpTextButton(
                        text = "Privacy policy",
                        onClick = onOpenPrivacyPolicy,
                        modifier = Modifier.padding(top = 12.dp),
                    )
                    YawpSectionTitle("Credits and licences", modifier = Modifier.padding(top = 34.dp, bottom = 8.dp))
                    Text(
                        text = "yawp is open-source software (MIT).\n" +
                            "Speech recognition runs on sherpa-onnx by the k2-fsa project (Apache-2.0) and ONNX Runtime by Microsoft (MIT).\n" +
                            "Parakeet models by NVIDIA (CC BY 4.0).\n" +
                            "Nemotron 3.5 ASR Streaming by NVIDIA (OpenMDW-1.1).\n" +
                            "Silero VAD by the Silero Team (MIT).\n" +
                            "Matching names by sound adapted from Hex by Christopher Langton (MIT).\n" +
                            "Kotlin by JetBrains, AndroidX and Jetpack Compose by Google, Commons Compress by Apache (Apache-2.0).\n" +
                            "Albert Sans typeface by the Albert Sans Project Authors (SIL OFL 1.1).",
                        fontSize = 14.sp,
                        lineHeight = 22.sp,
                        color = colors.dim,
                    )
                }
            }
        }
    }
}
