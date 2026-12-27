package io.github.bebhuvan.yawp.engine

import android.content.ComponentCallbacks2
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.DocumentsContract
import android.util.Log
import com.k2fsa.sherpa.onnx.OfflineRecognizer
import com.k2fsa.sherpa.onnx.OnlineRecognizer
import com.k2fsa.sherpa.onnx.OnlineStream
import com.k2fsa.sherpa.onnx.Vad
import io.github.bebhuvan.yawp.core.ChunkedAudioBuffer
import io.github.bebhuvan.yawp.core.CustomModel
import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.core.Hotwords
import io.github.bebhuvan.yawp.core.JoinedPhrases
import io.github.bebhuvan.yawp.core.LivePhrasePlanner
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.ModelFamily
import io.github.bebhuvan.yawp.core.ResolvedModelSpec
import io.github.bebhuvan.yawp.core.Seams
import io.github.bebhuvan.yawp.core.SoundAlike
import io.github.bebhuvan.yawp.core.TextProcessor
import io.github.bebhuvan.yawp.core.WavCodec
import io.github.bebhuvan.yawp.core.WordReplacement
import io.github.bebhuvan.yawp.data.AtomicFileOps
import io.github.bebhuvan.yawp.data.Cleaned
import io.github.bebhuvan.yawp.data.DictationSpeed
import io.github.bebhuvan.yawp.data.EarlyClean
import io.github.bebhuvan.yawp.data.FailedAudioOutcome
import io.github.bebhuvan.yawp.data.FilePagesRepository
import io.github.bebhuvan.yawp.data.HistoryStore
import io.github.bebhuvan.yawp.data.ImportCheck
import io.github.bebhuvan.yawp.data.InstallPhase
import io.github.bebhuvan.yawp.data.ListedFile
import io.github.bebhuvan.yawp.data.ModelInstaller
import io.github.bebhuvan.yawp.data.Pace
import io.github.bebhuvan.yawp.data.PagesRepository
import io.github.bebhuvan.yawp.data.RecordingSpool
import io.github.bebhuvan.yawp.data.SafPagesRepository
import io.github.bebhuvan.yawp.data.Settings
import io.github.bebhuvan.yawp.data.SettingsStore
import io.github.bebhuvan.yawp.data.SpeedLog
import io.github.bebhuvan.yawp.data.TextTransformer
import io.github.bebhuvan.yawp.data.UnfinishedRecording
import io.github.bebhuvan.yawp.data.UnfinishedStore
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

sealed interface EngineStatus {
    data class Loading(val model: String) : EngineStatus
    data class Ready(val model: String) : EngineStatus

    /** A dictation was asked for and the microphone is still opening. */
    data object Starting : EngineStatus
    data object Recording : EngineStatus
    data object Transcribing : EngineStatus
    data class Unavailable(val reason: String) : EngineStatus
}

data class DownloadProgress(
    val doneBytes: Long,
    val totalBytes: Long,
    val phase: InstallPhase = InstallPhase.DOWNLOADING,
    /** Seconds still to go, once that can be told. */
    val secondsLeft: Double? = null,
) {
    val fraction: Float
        get() = if (totalBytes > 0L) (doneBytes.toFloat() / totalBytes.toFloat()).coerceIn(0f, 1f) else 0f
}

data class DictationOutcome(
    val text: String,
    val typingText: String,
    val seconds: Float,
    val model: String,
    val isNote: Boolean,
    /** Whether the words also went into the history. */
    val keptInHistory: Boolean,
)

/** News of one dictation, on the main thread. Each names its [token], as a newer one may have begun. */
interface RecordingCallbacks {
    fun onLivePreview(token: Long, previewText: String)
    fun onFinished(token: Long, outcome: DictationOutcome)
    fun onCancelled(token: Long)
    fun onFailed(token: Long, reason: String)
}

data class YawpUiState(
    val status: EngineStatus = EngineStatus.Loading(ModelCatalog.DEFAULT_MODEL),
    val livePreview: String = "",
    val settings: Settings = Settings(),
    val history: List<Dictation> = emptyList(),
    val lastDictationText: String? = null,
    val installedModels: Set<String> = emptySet(),
    val modelSizes: Map<String, Long> = emptyMap(),
    val customModels: List<CustomModel> = emptyList(),
    val downloads: Map<String, DownloadProgress> = emptyMap(),
    /** Models asked for while another downloads, in the order they will be fetched. */
    val waitingDownloads: List<String> = emptyList(),
    /** Bytes that unfinished downloads left, to go on from. */
    val arrivedBytes: Map<String, Long> = emptyMap(),
    val installErrors: Map<String, String> = emptyMap(),
    val unfinished: List<UnfinishedRecording> = emptyList(),
    val recordingIsNote: Boolean = false,
    val recordingStartedAtMs: Long? = null,
    val speeds: List<DictationSpeed> = emptyList(),
) {
    /** Recording has stopped. A note is still a note, so its page stays up until it is written. */
    internal fun writingDown(isNote: Boolean): YawpUiState =
        copy(status = EngineStatus.Transcribing, recordingIsNote = isNote)
}

/**
 * Single process-wide coordinator owning the preloaded [OfflineRecognizer], Silero [Vad],
 * 16 kHz [AudioRecorder], settings, history, and unfinished WAV recovery (D15, D17, D26, D35).
 */
class YawpEngineCoordinator(private val context: Context) {
    private val yawpRoot = File(context.filesDir, "yawp")
    val modelsDir = File(yawpRoot, "models")
    private val defaultPagesDir = File(yawpRoot, "pages")
    private val detectorFile = File(File(modelsDir, ModelCatalog.DETECTOR_NAME), ModelCatalog.DETECTOR_FILENAME)
    private val externalModelsDir: File? = context.getExternalFilesDir("models")
    private val unfinishedDir = File(yawpRoot, "unfinished")
    private val settingsStore = SettingsStore(File(yawpRoot, "settings.json"))
    private val historyStore = HistoryStore(File(yawpRoot, "history.jsonl"))
    private val unfinishedStore = UnfinishedStore(unfinishedDir)
    private val installer = ModelInstaller(modelsDir)
    private val speedLog = SpeedLog(File(yawpRoot, "speed.jsonl"))

    private val worker: ScheduledExecutorService = Executors.newSingleThreadScheduledExecutor { r ->
        Thread(r, "yawp-transcriber")
    }
    private val stopExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "yawp-audio-stop")
    }
    private val downloadExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "yawp-downloader")
    }
    private val polishExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "yawp-polish")
    }

    // More than one, so a slow early sentence never holds up the last one.
    private val cleanExecutor = Executors.newFixedThreadPool(3) { r ->
        Thread(r, "yawp-clean")
    }
    private val settingsExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "yawp-settings")
    }
    private val pageIoExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "yawp-pages-io")
    }
    private val settingsLock = Any()
    private val mainHandler = Handler(Looper.getMainLooper())

    private val audioRecorder = AudioRecorder()
    private val gate = SessionGate()
    private val downloadCancels = HashMap<String, AtomicBoolean>()

    private val _state = MutableStateFlow(YawpUiState())
    val state: StateFlow<YawpUiState> = _state.asStateFlow()

    // Kept outside YawpUiState so 31.25 Hz microphone loudness ticks never recompose screens
    // or wake accessibility/IME state collectors.
    private val _level = MutableStateFlow(0f)
    val level: StateFlow<Float> = _level.asStateFlow()

    @Volatile private var cachedVocabulary: List<String> = emptyList()
    @Volatile private var cachedSoundAlike: SoundAlike = SoundAlike(emptyList())
    @Volatile private var cachedReplacementRules: List<WordReplacement> = emptyList()
    @Volatile private var cachedReplacements: TextProcessor.CompiledReplacements =
        TextProcessor.CompiledReplacements.EMPTY

    private val _toasts = Channel<String>(capacity = 16)
    val toasts: Flow<String> = _toasts.receiveAsFlow()
    private val _readyModels = Channel<String>(capacity = 16)

    /** Models that have arrived while another is in use, for the interface to offer. */
    val readyModels: Flow<String> = _readyModels.receiveAsFlow()

    // Owned exclusively by `worker`:
    private var loadedModelName: String? = null
    private var loadedFamily: ModelFamily? = null
    private var loadedThreads: Int = 0
    private var loadedPauseSeconds: Float = 0f
    /** When the model was last loaded or used. */
    private var modelUsedAtMs = 0L
    /** What the loaded model can spell; empty when it takes no vocabulary. */
    private var loadedTokens = ""
    private var hotwords = ""
    private var lastCleanProblem: String? = null
    private var recognizer: OfflineRecognizer? = null
    private var onlineRecognizer: OnlineRecognizer? = null
    private var loadedOnlineLanguage: String = "auto"
    private var vad: Vad? = null

    private fun hasLoadedModel(): Boolean = (recognizer != null || onlineRecognizer != null) && vad != null

    private var activeSession: ActiveSession? = null
    private var pendingSettingsReload: Settings? = null
    private var pendingConfigFuture: ScheduledFuture<*>? = null

    private class ActiveSession(
        val token: Long = SessionGate.NONE,
        val isNote: Boolean,
        val forPage: Boolean = false,
        /** Spoken into a password or no-learning field: typed there and kept nowhere. */
        val private: Boolean = false,
        val callbacks: RecordingCallbacks,
        var spool: RecordingSpool? = null,
        val modelName: String = "",
        val language: String = "auto",
    ) {
        val audio = ChunkedAudioBuffer()
        val phrases = JoinedPhrases()
        var failedSpool: RecordingSpool? = null
        var onlineStream: OnlineStream? = null
        var streamingText: String = ""
        val streamingEnergy = LivePhrasePlanner.AudibleWindow()

        fun releaseOnlineStream() {
            runCatching { onlineStream?.release() }
            onlineStream = null
        }

        fun discardSpools() {
            spool?.discard()
            spool = null
            failedSpool?.discard()
            failedSpool = null
        }

        /** Set while Auto-clean is on. */
        var early: EarlyClean? = null

        fun audible(from: Int, to: Int): Boolean =
            LivePhrasePlanner.hasAudibleEnergy(audio.slice(from, to))
        var fault: String? = null
        var decodeError: String? = null
        var stoppedByCap = false
    }

    init {
        yawpRoot.mkdirs()
        // Before anything can change them: a change made on top of the defaults would be saved
        // over the real settings. It is one small file.
        val settingsResult = settingsStore.load()
        _state.update { it.copy(settings = settingsResult.settings) }
        // Load history and model inventory off the main thread so startup never blocks UI
        // rendering or triggers ANRs on large histories.
        settingsExecutor.execute {
            modelsDir.mkdirs()
            defaultPagesDir.mkdirs()
            val historyWarning = orWarn("Couldn't read your history", null) { historyStore.open().warning }
            orWarn("Couldn't clear out old history", 0) {
                historyStore.prune(_state.value.settings.keep, System.currentTimeMillis() / 1000L)
            }
            val historyNewest = historyStore.itemsNewestFirst()

            _state.update {
                it.copy(
                    history = historyNewest,
                    lastDictationText = historyNewest.firstOrNull()?.text,
                    unfinished = unfinishedStore.list(),
                    speeds = orWarn("Couldn't read the speed timings", emptyList()) { speedLog.read() },
                )
            }
            refreshModelInventory()
            settingsResult.warning?.let { _toasts.trySend(it) }
            historyWarning?.let { _toasts.trySend(it) }

            worker.execute {
                configureEngine(_state.value.settings)
                // Copying a long recording takes seconds, too long for the main thread. No dictation
                // can start before this is done, so a spool found here is never one still in use.
                recoverInterruptedRecordings()
            }
        }
    }

    private fun recoverInterruptedRecordings() {
        val recovered = unfinishedStore.recoverSpools()
        if (recovered == 0) return
        _state.update { it.copy(unfinished = unfinishedStore.list()) }
        val noun = if (recovered == 1) "recording" else "recordings"
        _toasts.trySend("Recovered $recovered interrupted $noun")
    }

    /** A full or failing disk must not stop yawp from opening: says so and carries on. */
    private fun <T> orWarn(problem: String, fallback: T, action: () -> T): T = try {
        action()
    } catch (e: IOException) {
        _toasts.trySend("$problem: ${e.message}")
        fallback
    }

    fun ensureLoaded() {
        val status = _state.value.status
        if (status is EngineStatus.Unavailable) {
            val current = _state.value.settings
            worker.execute { configureEngine(current) }
        }
    }

    private fun onMain(action: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            action()
        } else {
            mainHandler.post(action)
        }
    }

    /**
     * Starts listening and returns the token that stops or cancels this dictation, or null when
     * another one is under way; then nothing happens and no callback comes. A [private] dictation
     * is typed and kept nowhere: no history, no recording on disk, nothing sent to Auto-clean.
     * One [forPage] is not kept in history either, as the caller puts it into the page.
     */
    fun startDictation(
        isNote: Boolean,
        forPage: Boolean = false,
        private: Boolean = false,
        callbacks: RecordingCallbacks,
    ): Long? {
        val token = gate.begin()
        if (token == SessionGate.NONE) return null
        if (isNote) {
            // Start while the Activity is in the foreground so Android 14+ allows microphone FGS
            // and long voice notes continue cleanly if the screen locks or the user switches apps.
            RecordingForegroundService.start(context, token)
        }
        _state.update {
            if (it.status is EngineStatus.Ready) {
                it.copy(
                    status = EngineStatus.Starting,
                    livePreview = "",
                    recordingIsNote = isNote,
                    recordingStartedAtMs = null,
                )
            } else {
                it
            }
        }
        worker.execute { openMicrophone(token, isNote, forPage, private, callbacks) }
        return token
    }

    private fun openMicrophone(
        token: Long,
        isNote: Boolean,
        forPage: Boolean,
        private: Boolean,
        callbacks: RecordingCallbacks,
    ) {
        if (!gate.isLive(token)) {
            endStart(token)
            onMain { callbacks.onCancelled(token) }
            return
        }
        val currentModel = loadedModelName
        val rec = recognizer
        val onlineRec = onlineRecognizer
        val detector = vad
        if ((rec == null && onlineRec == null) || detector == null || currentModel == null) {
            val reason = when (val s = _state.value.status) {
                is EngineStatus.Unavailable -> s.reason
                is EngineStatus.Loading -> "${ModelCatalog.displayTitle(s.model)} is getting ready"
                else -> "No speech model is ready"
            }
            endStart(token)
            onMain { callbacks.onFailed(token, reason) }
            return
        }

        var session: ActiveSession? = null
        val started: Result<Unit> = try {
            detector.reset()
            val spool = if (private) {
                null
            } else {
                orWarn("Recording without a safety copy", null) {
                    unfinishedStore.startSpool(System.currentTimeMillis() / 1000L)
                }
            }
            val sessionLanguage = loadedOnlineLanguage
            val created = ActiveSession(
                token = token,
                isNote = isNote,
                forPage = forPage,
                private = private,
                callbacks = callbacks,
                spool = spool,
                modelName = currentModel,
                language = sessionLanguage,
            )
            session = created
            if (onlineRec != null) {
                created.onlineStream = createOnlineStream(onlineRec, sessionLanguage)
            }
            activeSession = created
            val settings = _state.value.settings
            if (!private && autoCleans(settings)) {
                created.early = EarlyClean(cleanExecutor) { text ->
                    // A sentence may wait its turn here while the user cancels.
                    if (!gate.isWanted(token)) throw IOException("the dictation is over")
                    TextTransformer.autoClean(settings.transform, text, settings.vocabulary)
                }
                // Connecting can take a second; do it while the user speaks.
                cleanExecutor.execute { TextTransformer.connectAhead(settings.transform) }
            }

            audioRecorder.start(
                onSamples = { samples, loudness ->
                    _level.value = loudness
                    worker.execute {
                        onAudioFrame(samples)
                    }
                },
                onFault = { message ->
                    worker.execute {
                        onAudioFault(message)
                    }
                },
            )
        } catch (err: Throwable) {
            runCatching { audioRecorder.stopAndJoin() }
            Result.failure(err)
        }

        val active = session
        started.onSuccess {
            if (!gate.isLive(token)) {
                audioRecorder.stopAndJoin()
                active?.releaseOnlineStream()
                active?.discardSpools()
                activeSession = null
                endStart(token)
                onMain { callbacks.onCancelled(token) }
                return
            }
            try {
                if (_state.value.settings.sounds) {
                    CuePlayer.play(Cue.START)
                }
                _level.value = 0f
                _state.update {
                    it.copy(
                        status = EngineStatus.Recording,
                        livePreview = "",
                        recordingIsNote = isNote,
                        recordingStartedAtMs = SystemClock.elapsedRealtime(),
                    )
                }
            } catch (err: Throwable) {
                audioRecorder.stopAndJoin()
                active?.releaseOnlineStream()
                active?.discardSpools()
                activeSession = null
                endStart(token)
                val msg = err.message ?: "Could not start recording"
                onMain { callbacks.onFailed(token, msg) }
                return
            }
            wakeModel(rec)
        }.onFailure { err ->
            active?.releaseOnlineStream()
            active?.discardSpools()
            activeSession = null
            endStart(token)
            val msg = err.message ?: "Could not open the microphone"
            onMain { callbacks.onFailed(token, msg) }
        }
    }

    /**
     * Reads a model Android may have moved out of memory back in while the user starts to speak,
     * instead of after they stop. The microphone is open by then, and its sound waits its turn.
     * Only for offline Parakeet: other offline models can take seconds over silence, and streaming
     * Nemotron pages weights in directly on the user's first live audio chunk without wasting a
     * throwaway 1.6 s silence stream.
     */
    private fun wakeModel(rec: OfflineRecognizer?) {
        val now = SystemClock.elapsedRealtime()
        if (now - modelUsedAtMs >= MAY_BE_SWAPPED_MS) {
            if (rec != null && loadedFamily == ModelFamily.NEMO_TRANSDUCER) {
                runCatching { transcribeOnce(rec, FloatArray(WavCodec.SAMPLE_RATE)) }
                    .onSuccess { Log.i("yawp", "woke the model in ${SystemClock.elapsedRealtime() - now} ms") }
                    .onFailure { Log.w("yawp", "waking the model: ${it.message}") }
            }
        }
        modelUsedAtMs = now
    }

    /** A dictation that never got going is over; the engine is as it was before it. */
    private fun endStart(token: Long) {
        gate.end(token)
        RecordingForegroundService.stop(context, token)
        _state.update {
            // Another status means the engine is busy with something else and will say so itself.
            if (it.status is EngineStatus.Starting) {
                it.copy(
                    status = readyOrUnavailableStatus(),
                    recordingIsNote = false,
                    recordingStartedAtMs = null,
                )
            } else {
                it
            }
        }
    }

    /** Stops the dictation started as [token], or whichever is under way when it is null. */
    fun stopDictation(token: Long? = null, overrideAsNote: Boolean = false) {
        val targetToken = gate.stop(token)
        if (targetToken != SessionGate.NONE) closeMicrophone(targetToken, overrideAsNote)
    }

    /**
     * Discards the dictation started as [token], or whichever is under way when it is null: even
     * one that is already being written down, as long as its words have not been given out.
     */
    fun cancelDictation(token: Long? = null) {
        val targetToken = gate.cancel(token)
        if (targetToken != SessionGate.NONE) closeMicrophone(targetToken, overrideAsNote = false)
    }

    private fun closeMicrophone(targetToken: Long, overrideAsNote: Boolean) {
        val stoppedAt = SystemClock.elapsedRealtime()
        // Never blocks the UI thread: the capture thread is joined off it, and the work is
        // finished strictly after the last frame has arrived. The gate stays shut until then.
        audioRecorder.requestStop()
        stopExecutor.execute {
            audioRecorder.stopAndJoin()
            worker.execute {
                finishActiveSession(targetToken, overrideAsNote, stoppedAt)
            }
        }
    }

    private fun onAudioFrame(samples: FloatArray) {
        val session = activeSession ?: return
        val rec = recognizer
        val onlineRec = onlineRecognizer
        val detector = vad ?: return
        if (rec == null && onlineRec == null) return

        val prevSamples = session.audio.totalSamples
        session.audio.append(samples)
        session.spool?.let { spool ->
            try {
                spool.append(samples)
            } catch (e: IOException) {
                _toasts.trySend("Recording without a safety copy: ${e.message}")
                spool.closeWithoutDeleting()
                session.failedSpool = spool
                session.spool = null
            }
        }
        if (onlineRec != null) {
            // Keep only what has not been flushed to the spool yet, so a failed flush leaves zero gap.
            session.spool?.let { session.audio.discardBefore(it.flushedSamples) }
            session.streamingEnergy.push(samples)
            val stream = session.onlineStream
            if (stream != null && session.decodeError == null) {
                try {
                    stream.acceptWaveform(samples, WavCodec.SAMPLE_RATE)
                    if (gate.isLive(session.token)) {
                        var decodedAny = false
                        while (onlineRec.isReady(stream)) {
                            onlineRec.decode(stream)
                            decodedAny = true
                        }
                        if (decodedAny) {
                            val preview = onlineRec.getResult(stream).text.trim()
                            if (preview != session.streamingText) {
                                session.streamingText = preview
                                if (!session.private) _state.update { it.copy(livePreview = preview) }
                                onMain { session.callbacks.onLivePreview(session.token, preview) }
                                session.early?.hear(Seams.withoutLastWord(preview)) { text ->
                                    tidy(text, session.modelName, session.language)
                                }
                            }
                        }
                    }
                } catch (e: Throwable) {
                    session.decodeError = e.message ?: "Decoding failed"
                }
            }
        } else if (rec != null) {
            detector.acceptWaveform(samples)
            // Once stopped, what is left is decoded in one go at the end; decoding each phrase of a
            // backlog here first would only make the user wait for the same words twice.
            if (gate.isLive(session.token)) {
                decodeAndFree(session, rec, detector, livePreview = true)
                session.early?.hear(session.phrases.settled) { text ->
                    tidy(text, session.modelName, session.language)
                }
            }
        }

        if (!session.stoppedByCap &&
            prevSamples < MAX_RECORDING_SAMPLES &&
            session.audio.totalSamples >= MAX_RECORDING_SAMPLES
        ) {
            session.stoppedByCap = true
            _toasts.trySend("Recording reached 60-minute limit and stopped")
            stopDictation(session.token, overrideAsNote = session.isNote)
        }
    }

    /** Decodes the phrases that are ready, then lets go of the audio nothing needs any more. */
    private fun decodeAndFree(session: ActiveSession, rec: OfflineRecognizer, detector: Vad, livePreview: Boolean) {
        decodeCompletedPhrases(session, rec, detector, livePreview)
        LivePhrasePlanner.freeSettledAudio(session.audio, session.phrases) { until ->
            decodeQuietSpeech(session, rec, until)
        }
    }

    private fun onAudioFault(message: String) {
        val session = activeSession ?: return
        if (session.fault == null) {
            session.fault = "Microphone failed while recording: $message"
        }
        stopDictation(session.token, overrideAsNote = session.isNote)
    }

    private fun finishActiveSession(targetToken: Long, overrideAsNote: Boolean, stoppedAt: Long) {
        val session = activeSession
        if (session == null || session.token != targetToken) return
        activeSession = null
        if (_state.value.settings.sounds) {
            CuePlayer.play(Cue.STOP)
        }
        if (!gate.isWanted(targetToken)) {
            dropCancelled(session)
            return
        }
        val isNote = session.isNote || overrideAsNote
        _level.value = 0f
        _state.update { it.writingDown(isNote) }

        val decodingFrom = SystemClock.elapsedRealtime()
        val rec = recognizer
        val onlineRec = onlineRecognizer
        val detector = vad
        val modelName = loadedModelName ?: _state.value.settings.model
        val totalSamples = session.audio.totalSamples
        val seconds = totalSamples.toFloat() / WavCodec.SAMPLE_RATE.toFloat()

        val result: Result<String> = when {
            session.fault != null -> {
                session.releaseOnlineStream()
                Result.failure(IOException(session.fault))
            }
            onlineRec != null -> {
                runCatching {
                    val stream = session.onlineStream
                        ?: throw IOException("No speech stream is open")
                    try {
                        session.decodeError?.let { throw IOException(it) }
                        stream.acceptWaveform(FloatArray(STREAMING_TAIL_SAMPLES), WavCodec.SAMPLE_RATE)
                        stream.inputFinished()
                        while (onlineRec.isReady(stream)) onlineRec.decode(stream)
                        val heard = onlineRec.getResult(stream).text.trim()
                        if (isUnheardSpeech(heard, session.streamingEnergy.heard, totalSamples, session.private)) {
                            throw IOException("No words were recognised")
                        }
                        heard
                    } finally {
                        session.releaseOnlineStream()
                    }
                }
            }
            rec == null || detector == null -> Result.failure(IOException("No speech model is loaded"))
            else -> {
                runCatching {
                    session.phrases.stopped = true
                    detector.flush()
                    decodeCompletedPhrases(session, rec, detector, livePreview = false)
                    decodeTheRest(session, rec)
                    session.decodeError?.let { throw IOException(it) }
                    val heard = session.phrases.text
                    if (isUnheardSpeech(heard, session.phrases.foundSpeech, totalSamples, session.private)) {
                        throw IOException("No words were recognised")
                    }
                    heard
                }
            }
        }

        result.onSuccess { raw ->
            val currentSettings = _state.value.settings
            val cleaningFrom = SystemClock.elapsedRealtime()
            val local = tidy(raw, session.modelName, session.language).trim()
            val cleaned = session.early?.finish(local) ?: Cleaned(local)
            val displayText = cleaned.text.trim()
            val typingText = TextProcessor.forTyping(cleaned.text)
            val saves = goesIntoHistory(displayText, session.private, isNote, currentSettings.keep, session.forPage)

            val outcome = DictationOutcome(
                text = displayText,
                typingText = typingText,
                seconds = seconds,
                model = modelName,
                isNote = isNote,
                keptInHistory = saves,
            )
            val speed = DictationSpeed(
                at = System.currentTimeMillis() / 1000L,
                seconds = seconds,
                model = modelName,
                threads = loadedThreads,
                queuedMs = decodingFrom - stoppedAt,
                decodeMs = cleaningFrom - decodingFrom,
                cleanMs = SystemClock.elapsedRealtime() - cleaningFrom,
                autoClean = session.early != null,
            )
            unlessCancelled(session) {
                // The words go to the caller before any disk work, so typing feels instant.
                session.callbacks.onFinished(targetToken, outcome)
                worker.execute {
                    if (session.early != null) reportCleanProblem(cleaned.problem)
                    keepWords(session, outcome, speed)
                }
            }
        }.onFailure { err ->
            unlessCancelled(session) { worker.execute { keepAudio(session, err) } }
        }
    }

    /**
     * Runs [deliver] on the main thread, where Cancel is tapped too, unless the user cancelled
     * first. Nothing of a dictation is typed, copied or saved except through here.
     */
    private fun unlessCancelled(session: ActiveSession, deliver: () -> Unit) = onMain {
        if (gate.deliver(session.token)) deliver() else worker.execute { dropCancelled(session) }
    }

    private fun dropCancelled(session: ActiveSession) {
        session.releaseOnlineStream()
        session.discardSpools()
        onMain {
            session.callbacks.onCancelled(session.token)
            worker.execute { endSession(session) }
        }
    }

    private fun keepWords(session: ActiveSession, outcome: DictationOutcome, speed: DictationSpeed) {
        // Durations only: the words are private and never logged.
        Log.i("yawp", "$speed")

        val spool = session.spool ?: session.failedSpool
        val hadFailedSpool = session.failedSpool != null
        session.spool = null
        session.failedSpool = null
        val nowSec = System.currentTimeMillis() / 1000L
        settingsExecutor.execute {
            val unsaved = unfinishedStore.discardOnceSaved(spool, nowSec, incomplete = hadFailedSpool) {
                if (outcome.keptInHistory) {
                    historyStore.add(nowSec, outcome.seconds, outcome.model, outcome.text, starred = outcome.isNote)
                }
            }
            if (unsaved != null) {
                _toasts.trySend("Couldn't save to history: $unsaved")
                _state.update { it.copy(unfinished = unfinishedStore.list()) }
            }
            orWarn("Couldn't clear out old history", 0) {
                historyStore.prune(_state.value.settings.keep, nowSec)
            }
            _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
            try {
                val updatedSpeeds = speedLog.add(speed)
                _state.update { it.copy(speeds = updatedSpeeds) }
            } catch (e: IOException) {
                // Only a measurement: not worth interrupting anyone for.
                Log.w("yawp", "could not keep timings: ${e.message}")
            }
        }
        if (outcome.text.isNotEmpty() && !session.private) {
            _state.update { it.copy(lastDictationText = outcome.text) }
        }
        endSession(session)
    }

    private fun keepAudio(session: ActiveSession, err: Throwable) {
        val activeSpool = session.spool ?: session.failedSpool
        session.spool = null
        session.failedSpool = null
        val outcome = if (session.private) {
            activeSpool?.discard()
            FailedAudioOutcome.None
        } else {
            unfinishedStore.keepFailedAudio(
                spool = activeSpool,
                ramBaseSample = session.audio.baseSample,
                ramTotalSamples = session.audio.totalSamples,
                ramSlice = session.audio::slice,
                atEpochSeconds = System.currentTimeMillis() / 1000L,
                onError = { e -> _toasts.trySend("Couldn't keep the audio: ${e.message}") },
            )
        }
        _state.update { it.copy(unfinished = unfinishedStore.list()) }
        val reason = err.message ?: "Could not transcribe recording"
        val userReason = when (outcome) {
            is FailedAudioOutcome.Kept -> if (outcome.incomplete) {
                "$reason. Part of the audio kept under Unfinished recordings; the rest could not be saved."
            } else {
                "$reason. Audio kept under Unfinished recordings."
            }
            is FailedAudioOutcome.DeferredToRestart -> if (outcome.incomplete) {
                "$reason. Part of the audio comes back under Unfinished recordings when yawp restarts; the rest could not be saved."
            } else {
                "$reason. The audio comes back under Unfinished recordings when yawp restarts."
            }
            FailedAudioOutcome.None -> reason
        }
        onMain {
            session.callbacks.onFailed(session.token, userReason)
            worker.execute { endSession(session) }
        }
    }

    /** The next dictation may begin; always after the caller has had its news of this one. */
    private fun endSession(session: ActiveSession) {
        session.releaseOnlineStream()
        modelUsedAtMs = SystemClock.elapsedRealtime()
        gate.end(session.token)
        RecordingForegroundService.stop(context, session.token)
        _level.value = 0f
        _state.update {
            it.copy(
                status = readyOrUnavailableStatus(),
                livePreview = "",
                recordingIsNote = false,
                recordingStartedAtMs = null,
            )
        }
        applyPendingReloadIfIdle()
    }

    private fun drainSegmentEnds(detector: Vad): List<Int> {
        val ends = ArrayList<Int>()
        while (!detector.empty()) {
            val segment = detector.front()
            ends.add(segment.start.toInt() + segment.samples.size)
            detector.pop()
        }
        return ends
    }

    /** Decodes every phrase the detector has finished; on [livePreview] shows the text so far. */
    private fun decodeCompletedPhrases(
        session: ActiveSession,
        rec: OfflineRecognizer,
        detector: Vad,
        livePreview: Boolean,
    ) {
        val ends = drainSegmentEnds(detector)
        if (ends.isEmpty() || session.decodeError != null) return
        val decoded = try {
            session.phrases.decode(ends, session.audio.totalSamples, session::audible) { from, to ->
                transcribeSlice(rec, session.audio.slice(from, to))
            }
        } catch (e: Throwable) {
            session.decodeError = e.message ?: "Decoding failed"
            return
        }
        if (decoded && livePreview) {
            val preview = session.phrases.text
            // A password must not appear in readable letters on yawp's own surfaces.
            if (!session.private) _state.update { it.copy(livePreview = preview) }
            onMain { session.callbacks.onLivePreview(session.token, preview) }
        }
    }

    private fun createOnlineStream(
        rec: OnlineRecognizer,
        language: String = loadedOnlineLanguage,
    ): OnlineStream {
        val stream = rec.createStream(hotwords)
        if (language.isNotEmpty()) {
            stream.setOption("language", language)
        }
        return stream
    }

    private fun transcribeOnlineWhole(rec: OnlineRecognizer, samples: FloatArray): String {
        val stream = createOnlineStream(rec)
        return try {
            if (samples.isNotEmpty()) {
                stream.acceptWaveform(samples, WavCodec.SAMPLE_RATE)
                while (rec.isReady(stream)) rec.decode(stream)
            }
            stream.acceptWaveform(FloatArray(STREAMING_TAIL_SAMPLES), WavCodec.SAMPLE_RATE)
            stream.inputFinished()
            while (rec.isReady(stream)) rec.decode(stream)
            rec.getResult(stream).text
        } finally {
            stream.release()
        }
    }

    private fun transcribeSlice(rec: OfflineRecognizer, samples: FloatArray): String =
        LivePhrasePlanner.hear(samples) { transcribeOnce(rec, it) }

    private fun transcribeOnce(rec: OfflineRecognizer, samples: FloatArray): String {
        val stream = if (hotwords.isEmpty()) rec.createStream() else rec.createStream(hotwords)
        return try {
            stream.acceptWaveform(samples, WavCodec.SAMPLE_RATE)
            rec.decode(stream)
            rec.getResult(stream).text
        } finally {
            stream.release()
        }
    }

    fun retryUnfinished(recording: UnfinishedRecording) {
        worker.execute {
            if (activeSession != null) {
                _toasts.trySend("Wait for the current recording to finish")
                return@execute
            }
            val rec = recognizer
            val onlineRec = onlineRecognizer
            val detector = vad
            val modelName = loadedModelName
            val language = loadedOnlineLanguage
            if ((rec == null && onlineRec == null) || detector == null || modelName == null) {
                _toasts.trySend("Load a speech model first")
                return@execute
            }
            _state.update { it.copy(status = EngineStatus.Transcribing) }
            runCatching {
                val rawText = if (onlineRec != null) {
                    val stream = createOnlineStream(onlineRec, language)
                    try {
                        WavCodec.readWav16kMono(recording.file, RETRY_BLOCK_SAMPLES) { samples ->
                            stream.acceptWaveform(samples, WavCodec.SAMPLE_RATE)
                            while (onlineRec.isReady(stream)) onlineRec.decode(stream)
                        }
                        stream.acceptWaveform(FloatArray(STREAMING_TAIL_SAMPLES), WavCodec.SAMPLE_RATE)
                        stream.inputFinished()
                        while (onlineRec.isReady(stream)) onlineRec.decode(stream)
                        onlineRec.getResult(stream).text
                    } finally {
                        stream.release()
                    }
                } else {
                    val offlineRec = rec!!
                    val session = ActiveSession(isNote = true, callbacks = NoopCallbacks, modelName = modelName, language = language)
                    if (recording.seconds * WavCodec.SAMPLE_RATE <= JoinedPhrases.MAX_JOINED_SAMPLES) {
                        WavCodec.readWav16kMono(recording.file, RETRY_BLOCK_SAMPLES, session.audio::append)
                        val all = session.audio.totalSamples
                        if (session.audible(0, all)) {
                            session.phrases.decode(listOf(all), all, session::audible) { from, to ->
                                transcribeSlice(offlineRec, session.audio.slice(from, to))
                            }
                        }
                    } else {
                        detector.reset()
                        WavCodec.readWav16kMono(recording.file, RETRY_BLOCK_SAMPLES) { samples ->
                            session.audio.append(samples)
                            detector.acceptWaveform(samples)
                            decodeAndFree(session, offlineRec, detector, livePreview = false)
                            session.decodeError?.let { throw IOException(it) }
                        }
                        detector.flush()
                        decodeCompletedPhrases(session, offlineRec, detector, livePreview = false)
                        decodeTheRest(session, offlineRec)
                    }
                    session.decodeError?.let { throw IOException(it) }
                    session.phrases.text
                }

                val tidied = tidy(rawText, modelName, language).trim()
                if (tidied.isNotEmpty()) {
                    historyStore.add(
                        at = recording.at,
                        seconds = recording.seconds,
                        model = modelName,
                        text = tidied,
                        starred = true,
                    )
                    unfinishedStore.remove(recording.file)
                    _toasts.trySend("Recovered into history")
                } else {
                    _toasts.trySend("No speech found in that recording. It is still here, to try again or delete")
                }
            }.onFailure { e ->
                _toasts.trySend("Couldn't recover recording: ${e.message}")
            }

            _state.update {
                it.copy(
                    status = readyOrUnavailableStatus(),
                    history = historyStore.itemsNewestFirst(),
                    unfinished = unfinishedStore.list(),
                )
            }
        }
    }

    fun deleteUnfinished(recording: UnfinishedRecording) {
        settingsExecutor.execute {
            runCatching {
                unfinishedStore.remove(recording.file)
                _state.update { it.copy(unfinished = unfinishedStore.list()) }
            }.onFailure { e ->
                _toasts.trySend("Could not delete recording: ${e.message}")
            }
        }
    }

    fun updateSettings(transform: (Settings) -> Settings) {
        val current: Settings
        val updated: Settings
        val engineChanged: Boolean
        synchronized(settingsLock) {
            current = _state.value.settings
            updated = transform(current)
            if (updated == current) return
            if (updated.validate() != null) return
            _state.update { it.copy(settings = updated) }
            engineChanged = updated.model != current.model ||
                updated.language != current.language ||
                updated.threads != current.threads ||
                updated.pauseSeconds != current.pauseSeconds ||
                updated.vocabulary != current.vocabulary
        }

        val keepChanged = updated.keep != current.keep
        settingsExecutor.execute {
            runCatching {
                settingsStore.save(updated)
                if (keepChanged) {
                    historyStore.prune(updated.keep, System.currentTimeMillis() / 1000L)
                    _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
                }
            }.onFailure { e ->
                _toasts.trySend("Couldn't save settings: ${e.message}")
            }
        }

        if (engineChanged) {
            synchronized(settingsLock) {
                pendingConfigFuture?.cancel(false)
                pendingConfigFuture = worker.schedule({
                    if (activeSession != null) {
                        pendingSettingsReload = updated
                    } else {
                        configureEngine(updated)
                    }
                }, 600, TimeUnit.MILLISECONDS)
            }
        }
    }

    fun setStarred(id: Long, starred: Boolean) {
        settingsExecutor.execute {
            runCatching {
                if (historyStore.setStarred(id, starred)) {
                    _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
                }
            }.onFailure { e ->
                _toasts.trySend("Couldn't update history: ${e.message}")
            }
        }
    }

    fun removeHistory(id: Long): Dictation? {
        val target = _state.value.history.firstOrNull { it.id == id } ?: return null
        _state.update { it.copy(history = it.history.filterNot { item -> item.id == id }) }
        settingsExecutor.execute {
            runCatching {
                historyStore.remove(id)
                _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
            }.onFailure { e ->
                _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
                _toasts.trySend("Couldn't delete that dictation: ${e.message}")
            }
        }
        return target
    }

    /** Keeps words meant for a page that could not take them. */
    fun keepInHistory(outcome: DictationOutcome) {
        settingsExecutor.execute {
            orWarn("Couldn't save to history", Unit) {
                val nowSec = System.currentTimeMillis() / 1000L
                historyStore.add(nowSec, outcome.seconds, outcome.model, outcome.text, starred = outcome.isNote)
                _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
            }
        }
    }

    /** Puts [item] back; [onRestored] is called on the main thread once it is saved. */
    fun restoreHistory(item: Dictation, onRestored: () -> Unit = {}) {
        settingsExecutor.execute {
            orWarn("Couldn't bring that dictation back", Unit) {
                historyStore.restore(item)
                _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
                onMain(onRestored)
            }
        }
    }

    fun clearHistory() {
        settingsExecutor.execute {
            runCatching {
                historyStore.clear()
                _state.update { it.copy(history = emptyList()) }
                _toasts.trySend("History deleted")
            }.onFailure { e ->
                _toasts.trySend("Couldn't clear history: ${e.message}")
            }
        }
    }

    fun downloadModel(name: String) {
        val cancel = AtomicBoolean(false)
        synchronized(downloadCancels) {
            // It is downloading or waiting already.
            if (name in downloadCancels) return
            downloadCancels[name] = cancel
        }
        _state.update { state ->
            state.copy(
                waitingDownloads = state.waitingDownloads + name,
                installErrors = state.installErrors - name,
            )
        }
        // One thread, so the next begins when this one ends.
        downloadExecutor.execute {
            if (cancel.get()) {
                synchronized(downloadCancels) { downloadCancels.remove(name, cancel) }
                return@execute
            }
            val arrived = _state.value.arrivedBytes[name] ?: 0L
            _state.update { state ->
                state.copy(
                    waitingDownloads = state.waitingDownloads - name,
                    downloads = state.downloads +
                        (name to DownloadProgress(arrived, ModelCatalog.asset(name)?.bytes ?: 1L)),
                )
            }
            var pace: Pace? = null
            var error: String? = null
            var lastProgressEmitMs = 0L
            var lastPhase: InstallPhase? = null
            try {
                installer.install(
                    name = name,
                    cancel = cancel,
                    onPhaseProgress = { phase, done, total ->
                        val nowMs = System.currentTimeMillis()
                        val phaseChanged = phase != lastPhase
                        val seconds = System.nanoTime() / 1e9
                        val left = if (phase == InstallPhase.DOWNLOADING) {
                            (pace ?: Pace(seconds, done).also { pace = it }).left(seconds, done, total)
                        } else {
                            null
                        }
                        if (phaseChanged || done >= total || nowMs - lastProgressEmitMs >= 100L) {
                            lastProgressEmitMs = nowMs
                            lastPhase = phase
                            _state.update { state ->
                                if (name in state.downloads) {
                                    state.copy(
                                        downloads = state.downloads + (
                                            name to DownloadProgress(done, total, phase, left)
                                            ),
                                    )
                                } else {
                                    state
                                }
                            }
                        }
                    },
                )
            } catch (e: Exception) {
                // A time-out is an InterruptedIOException too, so only the flag tells a cancel.
                error = if (cancel.get()) null else e.message ?: "Download failed"
            } finally {
                synchronized(downloadCancels) {
                    downloadCancels.remove(name, cancel)
                }
            }

            _state.update { state ->
                val nextErrors = if (error != null) {
                    state.installErrors + (name to error)
                } else {
                    state.installErrors - name
                }
                state.copy(
                    downloads = state.downloads - name,
                    installErrors = nextErrors,
                )
            }
            refreshModelInventory()

            if (error == null && !cancel.get()) {
                val activeSettings = _state.value.settings
                // Auto-select or reload if this was the selected model (or first installed model).
                val starts = activeSettings.model == name || _state.value.status is EngineStatus.Unavailable
                if (starts) {
                    if (activeSettings.model != name &&
                        !isModelInstalledAnywhere(activeSettings.model)
                    ) {
                        updateSettings { it.copy(model = name) }
                    } else {
                        worker.execute { configureEngine(_state.value.settings) }
                    }
                }
                if (starts || name == ModelCatalog.DETECTOR_NAME) {
                    _toasts.trySend("${ModelCatalog.displayTitle(name)} ready")
                } else {
                    _readyModels.trySend(name)
                }
            }
        }
    }

    /** Stops a download, keeping what has arrived, or takes a waiting one out of the line. */
    fun cancelDownload(name: String) {
        val waiting = name in _state.value.waitingDownloads
        synchronized(downloadCancels) {
            downloadCancels[name]?.set(true)
            // It may be asked for again before its old turn comes, which then does nothing.
            if (waiting) downloadCancels.remove(name)
        }
        _state.update { it.copy(waitingDownloads = it.waitingDownloads - name) }
    }

    /** Deletes what an unfinished download left. Not in the line behind a long download. */
    fun discardDownload(name: String) {
        if (synchronized(downloadCancels) { name in downloadCancels }) return
        _state.update { it.copy(installErrors = it.installErrors - name) }
        thread(name = "yawp-discard") {
            runCatching { installer.discard(name) }.onFailure { e ->
                _toasts.trySend("Couldn't delete the unfinished download: ${e.message}")
            }
            refreshModelInventory()
        }
    }

    fun removeModel(name: String) {
        if (!ModelCatalog.isValidModelName(name)) {
            _toasts.trySend("Invalid model name")
            return
        }
        if (_state.value.settings.model == name) {
            _toasts.trySend("Switch to another model before deleting this one")
            return
        }
        downloadExecutor.execute {
            runCatching {
                installer.remove(name)
                externalModelsDir?.takeUnless { ModelCatalog.isPinned(name) }?.let { ext ->
                    val extDir = File(ext, name)
                    if (extDir.exists()) {
                        val doomed = File(ext, "$name.removing")
                        if (doomed.exists()) doomed.deleteRecursively()
                        if (extDir.renameTo(doomed)) {
                            doomed.deleteRecursively()
                        }
                    }
                }
                refreshModelInventory()
            }.onFailure { e ->
                _toasts.trySend("Couldn't remove model: ${e.message}")
            }
        }
    }

    /**
     * Imports a user-selected directory (containing a `kind` file and ONNX weights) from
     * Android's document tree picker into private `models/<name>/`.
     */
    fun importCustomModelTree(treeUri: Uri) {
        downloadExecutor.execute {
            runCatching {
                val resolver = context.contentResolver
                val treeDocId = DocumentsContract.getTreeDocumentId(treeUri)
                var folderName = treeDocId.substringAfterLast('/').substringAfterLast(':')
                    .replace(Regex("[^a-zA-Z0-9._-]"), "-")
                    .trim('.', '-')
                    .ifEmpty { "custom-${System.currentTimeMillis() / 1000}" }
                if (!ModelCatalog.isValidModelName(folderName)) {
                    folderName = "custom-${System.currentTimeMillis() / 1000}"
                }
                if (ModelCatalog.isPinned(folderName)) {
                    folderName = "$folderName-custom"
                }
                val canonicalModels = modelsDir.canonicalFile
                val destDir = File(modelsDir, folderName).canonicalFile
                if (destDir.parentFile != canonicalModels) {
                    throw IOException("Invalid target folder name '$folderName'")
                }
                val staging = File(modelsDir, ".fetch.import-$folderName")
                if (staging.exists()) staging.deleteRecursively()
                staging.mkdirs()

                try {
                    val files = listTree(resolver, treeUri, treeDocId)
                    val kind = files.firstOrNull { it.listed.path == "kind" }?.let { file ->
                        openDocument(resolver, file).reader().use { reader ->
                            val start = CharArray(ImportCheck.MAX_KIND_CHARS)
                            String(start, 0, reader.read(start).coerceAtLeast(0))
                        }
                    }
                    ImportCheck.layOut(
                        staging = staging,
                        kind = kind,
                        files = files.map { it.listed },
                        freeBytes = modelsDir.usableSpace,
                        threads = _state.value.settings.threads,
                    )
                    copyFiles(resolver, files, staging)
                    AtomicFileOps.syncAll(staging)
                    if (destDir.exists()) destDir.deleteRecursively()
                    if (!staging.renameTo(destDir)) {
                        throw IOException("Cannot finalize imported model")
                    }
                } finally {
                    if (staging.exists()) staging.deleteRecursively()
                }

                // Ensure silero-vad is available for custom-only users.
                var vadNote = ""
                if (!ModelCatalog.isInstalled(modelsDir, ModelCatalog.DETECTOR_NAME)) {
                    runCatching {
                        installer.install(
                            name = ModelCatalog.DETECTOR_NAME,
                            cancel = AtomicBoolean(false),
                        )
                    }.onFailure {
                        vadNote = " (connect to internet to fetch voice detector)"
                    }
                }
                refreshModelInventory()
                _toasts.trySend("Imported $folderName$vadNote")
            }.onFailure { e ->
                _toasts.trySend("Could not import model: ${e.message}")
            }
        }
    }

    /** A file in a picked folder, with the address Android reads it by. */
    private class PickedFile(val listed: ListedFile, val uri: Uri)

    private fun listTree(
        resolver: ContentResolver,
        treeUri: Uri,
        folderId: String,
        prefix: String = "",
        into: ArrayList<PickedFile> = ArrayList(),
    ): List<PickedFile> {
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE,
        )
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, folderId)
        val cursor = resolver.query(childrenUri, projection, null, null, null)
            ?: throw IOException("Android would not list the folder")
        cursor.use {
            while (it.moveToNext()) {
                val id = it.getString(0)
                val name = it.getString(1) ?: continue
                if (name.contains('/') || name == "." || name == "..") continue
                if (it.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR) {
                    listTree(resolver, treeUri, id, "$prefix$name/", into)
                } else {
                    // Some apps do not say how big a file is; the copy counts for itself.
                    val bytes = if (it.isNull(3)) 0L else it.getLong(3)
                    val uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
                    into.add(PickedFile(ListedFile("$prefix$name", bytes), uri))
                }
                if (into.size > ImportCheck.MAX_FILES) {
                    throw IOException("this folder holds over ${ImportCheck.MAX_FILES} files, so it is not one model")
                }
            }
        }
        return into
    }

    private fun openDocument(resolver: ContentResolver, file: PickedFile): InputStream =
        resolver.openInputStream(file.uri) ?: throw IOException("Unreadable file ${file.listed.path}")

    private fun copyFiles(resolver: ContentResolver, files: List<PickedFile>, destDir: File) {
        var copied = 0L
        val buffer = ByteArray(65_536)
        for (file in files) {
            openDocument(resolver, file).use { input ->
                FileOutputStream(File(destDir, file.listed.path)).use { output ->
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        copied += read
                        if (copied > ImportCheck.MAX_BYTES) throw IOException("it is over 4 GB, too large for a phone")
                        output.write(buffer, 0, read)
                    }
                }
            }
        }
    }

    fun onTrimMemory(level: Int) {
        if (shouldReleaseIdleEngineOnTrim(level)) {
            worker.execute {
                if (activeSession == null && (recognizer != null || onlineRecognizer != null)) {
                    releaseEngine()
                    _state.update {
                        it.copy(
                            status = EngineStatus.Unavailable(
                                "Model paused to free system memory; tap to reload",
                            ),
                        )
                    }
                }
            }
        }
    }

    /** Runs [action] on the thread every page is read and written on, one after another. */
    fun <T> pageIo(action: () -> T, onDone: (Result<T>) -> Unit) {
        pageIoExecutor.execute {
            val result = runCatching(action)
            onMain { onDone(result) }
        }
    }

    fun pagesRepository(): PagesRepository {
        val treeUriStr = _state.value.settings.pagesTreeUri
        if (!treeUriStr.isNullOrBlank()) {
            val saf = runCatching {
                SafPagesRepository(context, Uri.parse(treeUriStr))
            }.getOrNull()
            if (saf != null) return saf
        }
        return FilePagesRepository(defaultPagesDir)
    }

    fun setPagesTreeUri(treeUri: Uri?) {
        if (treeUri != null) {
            runCatching {
                context.contentResolver.takePersistableUriPermission(
                    treeUri,
                    Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
                )
            }
            updateSettings { it.copy(pagesTreeUri = treeUri.toString()) }
            _toasts.trySend("Pages folder updated")
        } else {
            updateSettings { it.copy(pagesTreeUri = null) }
            _toasts.trySend("Pages folder reset to default")
        }
    }

    /** Asks the AI service to rework [text]; [onResult] is called on the main thread. */
    fun polishText(
        instruction: String,
        text: String,
        onResult: (Result<String>) -> Unit,
    ) {
        val config = _state.value.settings.transform
        polishExecutor.execute {
            val res = runCatching {
                TextTransformer.run(config, instruction, text)
            }
            onMain { onResult(res) }
        }
    }

    /** What is left once the detector has given its last phrase. */
    private fun decodeTheRest(session: ActiveSession, rec: OfflineRecognizer) {
        decodeQuietSpeech(session, rec, session.audio.totalSamples)
        if (session.decodeError != null) return
        try {
            session.phrases.finish { from, to -> transcribeSlice(rec, session.audio.slice(from, to)) }
        } catch (e: Throwable) {
            session.decodeError = e.message ?: "Decoding failed"
        }
    }

    /**
     * Safety net matching `decode_trailing_audible` in `core/src/live.rs`: speech too quiet for the
     * detector, on its own or after louder phrases, is decoded up to [until] rather than dropped.
     */
    private fun decodeQuietSpeech(session: ActiveSession, rec: OfflineRecognizer, until: Int) {
        if (session.decodeError != null || until - session.phrases.decodedUntil < WavCodec.SAMPLE_RATE) return
        try {
            session.phrases.decodeQuiet(until, session::audible) { start, end ->
                transcribeSlice(rec, session.audio.slice(start, end))
            }
        } catch (e: Throwable) {
            session.decodeError = e.message ?: "Decoding failed"
        }
    }

    /**
     * Sets the engine up to listen for [vocabulary] and returns the terms in its form, or an
     * empty string (leaving the faster greedy decoding) when the model cannot use any.
     */
    private fun prepareHotwords(spec: ResolvedModelSpec, modelDir: File, vocabulary: List<String>): String {
        val tokensPath = when (spec) {
            is ResolvedModelSpec.Transducer -> spec.tokensPath
            is ResolvedModelSpec.OnlineTransducer -> spec.tokensPath
            else -> return ""
        }
        loadedTokens = File(tokensPath).readText()
        val terms = Hotwords.from(vocabulary, loadedTokens)
        if (terms.isEmpty()) return ""
        val pieces = Hotwords.pieces(loadedTokens).toByteArray(Charsets.UTF_8)
        return try {
            AtomicFileOps.replaceAtomically(File(modelDir, SherpaConfigBuilder.PIECES_FILENAME), pieces)
            terms
        } catch (e: IOException) {
            // Dictation without the vocabulary beats no dictation.
            _toasts.trySend("Couldn't prepare your vocabulary (${e.message}); dictating without it")
            ""
        }
    }

    private fun tidy(raw: String, modelName: String, language: String): String {
        val settings = _state.value.settings
        val compiledRules = if (settings.replacements == cachedReplacementRules) {
            cachedReplacements
        } else {
            TextProcessor.CompiledReplacements.compile(settings.replacements).also {
                cachedReplacements = it
                cachedReplacementRules = settings.replacements
            }
        }
        val names = if (ModelCatalog.writesEnglish(modelName, language)) {
            if (settings.vocabulary == cachedVocabulary) {
                cachedSoundAlike
            } else {
                SoundAlike(settings.vocabulary).also {
                    cachedSoundAlike = it
                    cachedVocabulary = settings.vocabulary
                }
            }
        } else {
            null
        }
        return TextProcessor.tidyText(
            raw = raw,
            compiledRules = compiledRules,
            spokenCommands = settings.spokenCommands,
            dropFillers = settings.dropFillers,
            // In another language the same spelling sounds different.
            names = names,
        )
    }

    private fun autoCleans(settings: Settings): Boolean =
        settings.autoClean && TextTransformer.canAutoClean(settings.transform)

    /** Says why Auto-clean failed, once per reason rather than after every dictation. */
    private fun reportCleanProblem(problem: String?) {
        if (problem != null && problem != lastCleanProblem) {
            _toasts.trySend("Auto-clean didn't work, so your words are as heard ($problem)")
        }
        lastCleanProblem = problem
    }

    fun emitToast(message: String) {
        _toasts.trySend(message)
    }

    fun refreshModelInventory() {
        val installed = LinkedHashSet<String>()
        val sizes = HashMap<String, Long>()
        for (curated in ModelCatalog.MODELS) {
            val dir = resolveModelDir(curated.name)
            if (dir != null) {
                installed.add(curated.name)
                sizes[curated.name] = ModelCatalog.diskUsage(dir)
            }
        }
        val arrived = ModelCatalog.MODELS
            .mapNotNull { curated -> ModelCatalog.asset(curated.name) }
            .associate { it.name to installer.arrivedBytes(it) }
            .filterValues { it > 0L }
        val customs = LinkedHashMap<String, CustomModel>()
        val scanDirs = listOfNotNull(modelsDir, externalModelsDir)
        for (root in scanDirs) {
            for (custom in ModelCatalog.customModelsIn(root)) {
                customs.putIfAbsent(custom.name, custom)
                val dir = File(root, custom.name)
                installed.add(custom.name)
                sizes.putIfAbsent(custom.name, ModelCatalog.diskUsage(dir))
            }
        }
        _state.update {
            it.copy(
                installedModels = installed,
                modelSizes = sizes,
                arrivedBytes = arrived,
                customModels = customs.values.sortedBy { c -> c.name },
            )
        }
    }

    private fun resolveModelDir(name: String): File? {
        if (!ModelCatalog.isValidModelName(name)) return null
        val internal = File(modelsDir, name)
        if (ModelCatalog.isComplete(internal)) return internal
        // Files on shared storage were never checked, so they may not pass for a checked download.
        if (ModelCatalog.isPinned(name)) return null
        val external = externalModelsDir?.let { File(it, name) }
        if (external != null && ModelCatalog.isComplete(external)) return external
        return null
    }

    private fun isModelInstalledAnywhere(name: String): Boolean = resolveModelDir(name) != null

    private fun applyPendingReloadIfIdle() {
        val pending = pendingSettingsReload
        if (pending != null && activeSession == null) {
            pendingSettingsReload = null
            configureEngine(pending)
        }
    }

    private fun configureEngine(config: Settings) {
        if (hasLoadedModel() &&
            loadedModelName == config.model &&
            loadedThreads == config.threads
        ) {
            val updatedHotwords = Hotwords.updateInPlace(hotwords, config.vocabulary, loadedTokens)
            if (updatedHotwords != null) {
                hotwords = updatedHotwords
                if (onlineRecognizer != null && ModelCatalog.supportsLanguageChoice(config.model)) {
                    loadedOnlineLanguage = ModelCatalog.effectiveLanguage(config.language)
                }
                if (loadedPauseSeconds != config.pauseSeconds) {
                    runCatching {
                        val newVad = loadVad(config.pauseSeconds)
                        vad?.release()
                        vad = newVad
                        loadedPauseSeconds = config.pauseSeconds
                    }
                }
                return
            }
        }

        // Release old native recognizer BEFORE allocating the next so both never sit in RAM.
        releaseEngine()
        _state.update { it.copy(status = EngineStatus.Loading(config.model)) }

        try {
            val modelDir = resolveModelDir(config.model)
                ?: throw IOException("${ModelCatalog.displayTitle(config.model)} isn't downloaded yet")
            if (!detectorFile.isFile) {
                fetchDetector()
                return
            }
            val onnxBytes = ModelCatalog.estimateOnnxBytes(modelDir)
            when (val memCheck = MemoryGuard.checkForModel(context, onnxBytes)) {
                is MemoryCheckResult.Insufficient -> {
                    throw IOException(
                        "Not enough free memory (${memCheck.availableMb} MB free, " +
                            "needs ~${memCheck.requiredMb} MB). Try Parakeet Fast or close other apps.",
                    )
                }
                MemoryCheckResult.Ok -> Unit
            }

            val spec = ModelCatalog.resolveSpec(modelDir, config.threads)
            hotwords = prepareHotwords(spec, modelDir, config.vocabulary)
            val piecesPath = File(modelDir, SherpaConfigBuilder.PIECES_FILENAME).absolutePath
                .takeIf { hotwords.isNotEmpty() }
            if (spec is ResolvedModelSpec.OnlineTransducer) {
                val onlineConfig = SherpaConfigBuilder.buildOnlineRecognizerConfig(spec, piecesPath = piecesPath)
                val newOnline = OnlineRecognizer(config = onlineConfig)
                val newVad = try {
                    loadVad(config.pauseSeconds)
                } catch (e: Throwable) {
                    newOnline.release()
                    throw e
                }
                loadedOnlineLanguage = if (ModelCatalog.supportsLanguageChoice(config.model)) {
                    ModelCatalog.effectiveLanguage(config.language)
                } else {
                    spec.language
                }
                // Warm-up decode (1 s of silence) pays ONNX Runtime's one-off setup cost up front.
                runCatching {
                    transcribeOnlineWhole(newOnline, FloatArray(WavCodec.SAMPLE_RATE))
                }.onFailure { err ->
                    newVad.release()
                    newOnline.release()
                    throw IOException("Warm-up decode failed: ${err.message}", err)
                }
                onlineRecognizer = newOnline
                vad = newVad
            } else {
                val recConfig = SherpaConfigBuilder.buildRecognizerConfig(spec, piecesPath = piecesPath)
                val newRecognizer = OfflineRecognizer(config = recConfig)
                val newVad = try {
                    loadVad(config.pauseSeconds)
                } catch (e: Throwable) {
                    newRecognizer.release()
                    throw e
                }

                // Warm-up decode (1 s of silence) pays ONNX Runtime's one-off setup cost up front.
                runCatching {
                    transcribeSlice(newRecognizer, FloatArray(WavCodec.SAMPLE_RATE))
                }.onFailure { err ->
                    newVad.release()
                    newRecognizer.release()
                    throw IOException("Warm-up decode failed: ${err.message}", err)
                }

                recognizer = newRecognizer
                vad = newVad
            }
            loadedModelName = config.model
            loadedFamily = spec.family
            loadedThreads = config.threads
            loadedPauseSeconds = config.pauseSeconds
            modelUsedAtMs = SystemClock.elapsedRealtime()
            _state.update { it.copy(status = EngineStatus.Ready(config.model)) }
        } catch (e: Throwable) {
            releaseEngine()
            _state.update {
                it.copy(
                    status = EngineStatus.Unavailable(
                        e.message ?: "No speech model available",
                    ),
                )
            }
        }
    }

    /**
     * Downloads the small voice detector by itself, for a model that came without it, and then
     * loads the model. Until then the model shows as loading, so nothing asks for it again.
     */
    private fun fetchDetector() {
        downloadExecutor.execute {
            try {
                // A model download that was already queued may have brought it.
                if (!detectorFile.isFile) installer.install(ModelCatalog.DETECTOR_NAME, AtomicBoolean(false))
                worker.execute { configureEngine(_state.value.settings) }
            } catch (e: Exception) {
                val reason = "yawp still needs its voice detector, a download of under 1 MB (${e.message}). " +
                    "Connect to the internet and open yawp again"
                _state.update {
                    if (it.status is EngineStatus.Loading) it.copy(status = EngineStatus.Unavailable(reason)) else it
                }
            }
        }
    }

    private fun loadVad(pauseSeconds: Float): Vad {
        val rules = LivePhrasePlanner.PhraseRules(minPauseSeconds = pauseSeconds)
        val config = SherpaConfigBuilder.buildVadConfig(detectorFile.absolutePath, rules)
        return Vad(config = config)
    }

    private fun releaseEngine() {
        runCatching { vad?.release() }
        vad = null
        runCatching { recognizer?.release() }
        recognizer = null
        runCatching { onlineRecognizer?.release() }
        onlineRecognizer = null
        loadedOnlineLanguage = "auto"
        loadedModelName = null
        loadedFamily = null
        loadedThreads = 0
        loadedPauseSeconds = 0f
        loadedTokens = ""
        hotwords = ""
    }

    private fun readyOrUnavailableStatus(): EngineStatus {
        val loaded = loadedModelName
        return if (hasLoadedModel() && loaded != null) {
            EngineStatus.Ready(loaded)
        } else {
            EngineStatus.Unavailable("No speech model is loaded")
        }
    }

    private object NoopCallbacks : RecordingCallbacks {
        override fun onLivePreview(token: Long, previewText: String) = Unit
        override fun onFinished(token: Long, outcome: DictationOutcome) = Unit
        override fun onCancelled(token: Long) = Unit
        override fun onFailed(token: Long, reason: String) = Unit
    }

    companion object {
        /** Unused for this long, the model may have been moved out of memory (DECISIONS.md D78). */
        private const val MAY_BE_SWAPPED_MS = 60_000L

        /** How much of a kept recording is read at a time: a tenth of a second. */
        private const val RETRY_BLOCK_SAMPLES = WavCodec.SAMPLE_RATE / 10

        /** Trailing silence fed to a streaming recognizer on Stop so the last 560 ms chunk flushes. */
        private const val STREAMING_TAIL_SAMPLES = WavCodec.SAMPLE_RATE * 6 / 10

        const val MAX_RECORDING_SAMPLES = WavCodec.SAMPLE_RATE * 3600 // 60 minutes

        /**
         * Android 14+ (API 34+) no longer delivers `TRIM_MEMORY_COMPLETE`, only `TRIM_MEMORY_UI_HIDDEN`
         * and `TRIM_MEMORY_BACKGROUND`. Unload only once the whole process enters the background LRU list,
         * never on `TRIM_MEMORY_UI_HIDDEN` when the companion app hides while the IME is in use.
         */
        internal fun shouldReleaseIdleEngineOnTrim(level: Int): Boolean =
            level >= ComponentCallbacks2.TRIM_MEMORY_BACKGROUND
    }
}
