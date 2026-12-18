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
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.bebhuvan.yawp.BuildConfig
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.ui.components.YawpHairline
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily

@Composable
fun AboutScreen(
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalYawpColors.current
    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.paper),
    ) {
        SubpageTopBar(title = "About yawp", onBack = onBack)

        Box(
            contentAlignment = Alignment.TopCenter,
            modifier = Modifier.fillMaxSize(),
        ) {
            Column(
                modifier = Modifier
                    .widthIn(max = 680.dp)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 20.dp, vertical = 28.dp),
            ) {
                Image(
                    painter = painterResource(R.drawable.ic_yawp_mark),
                    contentDescription = null,
                    modifier = Modifier.size(48.dp),
                )
                Spacer(Modifier.height(14.dp))
                Text(
                    text = "yawp",
                    fontFamily = NewsreaderFontFamily,
                    fontSize = 30.sp,
                    fontWeight = FontWeight.Normal,
                    color = colors.ink,
                )
                Text(
                    text = "Version ${BuildConfig.VERSION_NAME}",
                    fontSize = 13.sp,
                    color = colors.dim,
                )
                Spacer(Modifier.height(18.dp))
                Text(
                    text = "Fast, private voice typing. Everything happens on this device: no account, no cloud, and no network access except when you choose to download a speech model.",
                    fontSize = 14.5.sp,
                    lineHeight = 22.sp,
                    color = colors.ink,
                )
                Spacer(Modifier.height(22.dp))
                YawpHairline()
                Spacer(Modifier.height(16.dp))
                Text(
                    text = "Credits & licences",
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                )
                Spacer(Modifier.height(6.dp))
                Text(
                    text = "yawp is open-source software (MIT).\n" +
                        "Speech recognition and Silero VAD run via sherpa-onnx (Apache-2.0) and ONNX Runtime.\n" +
                        "Parakeet models by NVIDIA (CC BY 4.0).\n" +
                        "Newsreader typeface by Production Type (SIL OFL 1.1).",
                    fontSize = 13.sp,
                    lineHeight = 20.sp,
                    color = colors.dim,
                )
            }
        }
    }
}
