package io.github.bebhuvan.yawp.ui.screens

import io.github.bebhuvan.yawp.ui.components.YawpSectionTitle
import io.github.bebhuvan.yawp.ui.components.YawpPageHeader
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
                        modifier = Modifier.size(52.dp),
                    )
                    Spacer(Modifier.height(18.dp))
                    Text(
                        text = "Private voice typing. Everything happens on this phone: no account, no cloud, and no network except when you choose to download a speech model.",
                        fontFamily = NewsreaderFontFamily,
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
                    YawpSectionTitle("Credits and licences", modifier = Modifier.padding(top = 34.dp, bottom = 8.dp))
                    Text(
                        text = "yawp is open-source software (MIT).\n" +
                            "Speech recognition and Silero VAD run on sherpa-onnx (Apache-2.0) and ONNX Runtime.\n" +
                            "Parakeet models by NVIDIA (CC BY 4.0).\n" +
                            "Newsreader typeface by Production Type (SIL OFL 1.1).",
                        fontSize = 14.sp,
                        lineHeight = 22.sp,
                        color = colors.dim,
                    )
                }
            }
        }
    }
}
