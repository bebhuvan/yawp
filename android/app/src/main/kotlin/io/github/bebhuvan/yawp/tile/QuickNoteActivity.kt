package io.github.bebhuvan.yawp.tile

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import io.github.bebhuvan.yawp.MainActivity
import io.github.bebhuvan.yawp.R
import io.github.bebhuvan.yawp.YawpApplication
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.engine.DictationOutcome
import io.github.bebhuvan.yawp.engine.EngineStatus
import io.github.bebhuvan.yawp.engine.RecordingCallbacks
import io.github.bebhuvan.yawp.engine.YawpEngineCoordinator
import io.github.bebhuvan.yawp.engine.concernsSurface
import io.github.bebhuvan.yawp.ui.components.VoiceLine
import io.github.bebhuvan.yawp.ui.components.VoiceMode
import io.github.bebhuvan.yawp.ui.theme.LocalYawpColors
import io.github.bebhuvan.yawp.ui.theme.NewsreaderFontFamily
import io.github.bebhuvan.yawp.ui.theme.YawpTheme
import kotlinx.coroutines.delay

/**
 * Translucent bottom-capsule activity launched from [QuickNoteTileService] to capture a starred
 * voice note (D29) and optionally copy it to the clipboard without opening the full app.
 */
class QuickNoteActivity : ComponentActivity() {
    private lateinit var coordinator: YawpEngineCoordinator
    private val notice = mutableStateOf<String?>(null)
    private val doneText = mutableStateOf<String?>(null)
    private val note = mutableStateOf<Long?>(null)

    // One recording per tap on the tile. Listening again by itself after "Didn't catch that"
    // would leave the microphone on with nobody expecting it.
    private val wantsRecording = mutableStateOf(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        coordinator = (application as YawpApplication).coordinator
        coordinator.ensureLoaded()
        wantsRecording.value = savedInstanceState == null

        setContent {
            val state by coordinator.state.collectAsState()
            val currentNotice by notice
            val savedText by doneText
            val ownNote by note
            val wanted by wantsRecording

            val keepAwake = state.status is EngineStatus.Recording || state.status is EngineStatus.Transcribing
            LaunchedEffect(keepAwake) {
                if (keepAwake) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            }

            LaunchedEffect(state.status, wanted) {
                if (wanted && state.status is EngineStatus.Ready) {
                    wantsRecording.value = false
                    beginNoteRecording()
                }
            }

            LaunchedEffect(savedText) {
                if (savedText != null) {
                    delay(1100)
                    finish()
                }
            }

            YawpTheme(appearance = state.settings.appearance) {
                val colors = LocalYawpColors.current
                val isListening = state.status is EngineStatus.Recording && ownNote != null
                val isWriting = state.status is EngineStatus.Transcribing
                val mode = when {
                    isListening -> VoiceMode.LISTENING
                    isWriting -> VoiceMode.WRITING
                    savedText != null -> VoiceMode.DONE
                    else -> VoiceMode.RESTING
                }
                val title = when {
                    isListening -> "Listening · Note"
                    isWriting -> "Saving note…"
                    savedText != null -> "Saved & copied"
                    currentNotice != null -> currentNotice!!
                    state.status is EngineStatus.Loading -> {
                        "Loading ${ModelCatalog.displayTitle((state.status as EngineStatus.Loading).model)}…"
                    }

                    else -> "yawp Note"
                }

                Box(
                    contentAlignment = Alignment.BottomCenter,
                    modifier = Modifier
                        .fillMaxSize()
                        .clickable(
                            interactionSource = remember { MutableInteractionSource() },
                            indication = null,
                        ) {
                            if (!isListening && !isWriting) finish()
                        }
                        .navigationBarsPadding()
                        .padding(horizontal = 16.dp, vertical = 20.dp),
                ) {
                    Column(
                        modifier = Modifier
                            .widthIn(max = 420.dp)
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(18.dp))
                            .background(colors.capsuleBg)
                            .border(1.dp, colors.capsuleDim.copy(alpha = 0.25f), RoundedCornerShape(18.dp))
                            .clickable(
                                interactionSource = remember { MutableInteractionSource() },
                                indication = null,
                            ) {
                                if (ownNote == null && savedText == null) wantsRecording.value = true
                            }
                            .padding(horizontal = 16.dp, vertical = 14.dp),
                    ) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text(
                                text = title,
                                fontSize = 13.5.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = if (isListening) colors.capsuleVoice else colors.capsuleFg,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f),
                            )
                            Box(
                                contentAlignment = Alignment.Center,
                                modifier = Modifier
                                    .size(32.dp)
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(colors.capsuleFg.copy(alpha = 0.1f))
                                    .clickable {
                                        ownNote?.let { coordinator.cancelDictation(it) }
                                        finish()
                                    },
                            ) {
                                Icon(
                                    painter = painterResource(R.drawable.ic_close),
                                    contentDescription = "Cancel",
                                    tint = colors.capsuleFg,
                                    modifier = Modifier.size(16.dp),
                                )
                            }
                            if (isListening) {
                                Box(
                                    contentAlignment = Alignment.Center,
                                    modifier = Modifier
                                        .height(32.dp)
                                        .clip(RoundedCornerShape(8.dp))
                                        .background(colors.capsuleVoice)
                                        .clickable { coordinator.stopDictation(ownNote, overrideAsNote = true) }
                                        .padding(horizontal = 12.dp),
                                ) {
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                                    ) {
                                        Icon(
                                            painter = painterResource(R.drawable.ic_check),
                                            contentDescription = "Save note",
                                            tint = colors.capsuleBg,
                                            modifier = Modifier.size(15.dp),
                                        )
                                        Text(
                                            text = "Save",
                                            fontSize = 13.sp,
                                            fontWeight = FontWeight.SemiBold,
                                            color = colors.capsuleBg,
                                        )
                                    }
                                }
                            }
                        }

                        Spacer(Modifier.height(10.dp))

                        VoiceLine(
                            mode = mode,
                            level = state.level,
                            height = 28.dp,
                            points = 40,
                            breath = 0.14,
                            customColor = if (isListening || savedText != null) colors.capsuleVoice else colors.capsuleFg,
                        )

                        val preview = savedText ?: state.livePreview
                        if (preview.isNotEmpty()) {
                            Spacer(Modifier.height(6.dp))
                            Text(
                                text = preview,
                                fontFamily = NewsreaderFontFamily,
                                fontSize = 15.5.sp,
                                color = colors.capsuleFg,
                                maxLines = 3,
                                overflow = TextOverflow.StartEllipsis,
                            )
                        }
                    }
                }
            }
        }
    }

    private fun beginNoteRecording() {
        val hasMic = ContextCompat.checkSelfPermission(
            this,
            Manifest.permission.RECORD_AUDIO,
        ) == PackageManager.PERMISSION_GRANTED
        if (!hasMic) {
            notice.value = "Allow microphone in yawp"
            startActivity(
                Intent(this, MainActivity::class.java).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                },
            )
            finish()
            return
        }
        notice.value = null
        note.value = coordinator.startDictation(
            isNote = true,
            callbacks = object : RecordingCallbacks {
                override fun onLivePreview(token: Long, previewText: String) = Unit

                override fun onFinished(token: Long, outcome: DictationOutcome) {
                    if (!concernsSurface(note.value, token)) return
                    note.value = null
                    if (outcome.text.isEmpty()) {
                        notice.value = "Didn't catch that · tap to try again"
                        return
                    }
                    val cm = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                    runCatching { cm?.setPrimaryClip(ClipData.newPlainText("yawp note", outcome.text)) }
                    doneText.value = outcome.text
                }

                override fun onCancelled(token: Long) {
                    if (!concernsSurface(note.value, token)) return
                    note.value = null
                    finish()
                }

                override fun onFailed(token: Long, reason: String) {
                    if (!concernsSurface(note.value, token)) return
                    note.value = null
                    notice.value = reason
                }
            },
        )
        if (note.value == null) notice.value = "yawp is already listening"
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // The tile was tapped again while this was still open.
        if (note.value == null && doneText.value == null) wantsRecording.value = true
    }

    override fun onStop() {
        super.onStop()
        wantsRecording.value = false
        // Also while the microphone is still opening, or it would stay on unseen.
        note.value?.let { coordinator.stopDictation(it, overrideAsNote = true) }
    }
}
