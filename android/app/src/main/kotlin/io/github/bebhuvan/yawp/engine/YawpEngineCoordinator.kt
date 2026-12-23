package io.github.bebhuvan.yawp.engine

import android.content.ComponentCallbacks2
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.DocumentsContract
import android.util.Log
import com.k2fsa.sherpa.onnx.OfflineRecognizer
import com.k2fsa.sherpa.onnx.Vad
import io.github.bebhuvan.yawp.core.ChunkedAudioBuffer
import io.github.bebhuvan.yawp.core.CustomModel
import io.github.bebhuvan.yawp.core.Dictation
import io.github.bebhuvan.yawp.core.Hotwords
import io.github.bebhuvan.yawp.core.JoinedPhrases
import io.github.bebhuvan.yawp.core.LivePhrasePlanner
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.ResolvedModelSpec
import io.github.bebhuvan.yawp.core.TextProcessor
import io.github.bebhuvan.yawp.core.WavCodec
import io.github.bebhuvan.yawp.data.AtomicFileOps
import io.github.bebhuvan.yawp.data.Cleaned
import io.github.bebhuvan.yawp.data.DictationSpeed
import io.github.bebhuvan.yawp.data.EarlyClean
import io.github.bebhuvan.yawp.data.FilePagesRepository
import io.github.bebhuvan.yawp.data.HistoryStore
import io.github.bebhuvan.yawp.data.InstallPhase
import io.github.bebhuvan.yawp.data.Keep
import io.github.bebhuvan.yawp.data.ModelInstaller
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
import java.io.InterruptedIOException
import java.util.concurrent.Executors
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

sealed interface EngineStatus {
    data class Loading(val model: String) : EngineStatus
    data class Ready(val model: String) : EngineStatus
    data object Recording : EngineStatus
    data object Transcribing : EngineStatus
    data class Unavailable(val reason: String) : EngineStatus
}

data class DownloadProgress(
    val doneBytes: Long,
    val totalBytes: Long,
    val phase: InstallPhase = InstallPhase.DOWNLOADING,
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
)

interface RecordingCallbacks {
    fun onLivePreview(previewText: String)
    fun onFinished(outcome: DictationOutcome)
    fun onCancelled()
    fun onFailed(reason: String)
}

data class YawpUiState(
    val status: EngineStatus = EngineStatus.Loading(ModelCatalog.DEFAULT_MODEL),
    val level: Float = 0f,
    val livePreview: String = "",
    val settings: Settings = Settings(),
    val history: List<Dictation> = emptyList(),
    val lastDictationText: String? = null,
    val installedModels: Set<String> = emptySet(),
    val modelSizes: Map<String, Long> = emptyMap(),
    val customModels: List<CustomModel> = emptyList(),
    val downloads: Map<String, DownloadProgress> = emptyMap(),
    val installErrors: Map<String, String> = emptyMap(),
    val unfinished: List<UnfinishedRecording> = emptyList(),
    val recordingIsNote: Boolean = false,
    val speeds: List<DictationSpeed> = emptyList(),
)

/**
 * Single process-wide coordinator owning the preloaded [OfflineRecognizer], Silero [Vad],
 * 16 kHz [AudioRecorder], settings, history, and unfinished WAV recovery (D15, D17, D26, D35).
 */
class YawpEngineCoordinator(private val context: Context) {
    private val yawpRoot = File(context.filesDir, "yawp")
    val modelsDir = File(yawpRoot, "models")
    private val defaultPagesDir = File(yawpRoot, "pages")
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
    private val sessionGeneration = AtomicLong(0L)
    private val activeSessionToken = AtomicLong(0L)
    private val downloadCancels = HashMap<String, AtomicBoolean>()

    private val _state = MutableStateFlow(YawpUiState())
    val state: StateFlow<YawpUiState> = _state.asStateFlow()

    private val _toasts = Channel<String>(capacity = 16)
    val toasts: Flow<String> = _toasts.receiveAsFlow()

    // Owned exclusively by `worker`:
    private var loadedModelName: String? = null
    private var loadedThreads: Int = 0
    private var loadedPauseSeconds: Float = 0f
    /** What the loaded model can spell; empty when it takes no vocabulary. */
    private var loadedTokens = ""
    private var hotwords = ""
    private var lastCleanProblem: String? = null
    private var recognizer: OfflineRecognizer? = null
    private var vad: Vad? = null

    private var activeSession: ActiveSession? = null
    private var pendingSettingsReload: Settings? = null
    private var pendingConfigFuture: ScheduledFuture<*>? = null

    private class ActiveSession(
        val token: Long = 0L,
        val isNote: Boolean,
        val callbacks: RecordingCallbacks,
        var spool: RecordingSpool? = null,
    ) {
        val audio = ChunkedAudioBuffer()
        val phrases = JoinedPhrases()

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
        modelsDir.mkdirs()
        defaultPagesDir.mkdirs()
        val settingsResult = settingsStore.load()
        val historyResult = historyStore.open()
        val nowSec = System.currentTimeMillis() / 1000L
        historyStore.prune(settingsResult.settings.keep, nowSec)
        val recoveredSpools = runCatching { unfinishedStore.recoverSpools() }.getOrDefault(0)
        val historyNewest = historyStore.itemsNewestFirst()

        _state.update {
            it.copy(
                settings = settingsResult.settings,
                history = historyNewest,
                lastDictationText = historyNewest.firstOrNull()?.text,
                unfinished = unfinishedStore.list(),
                speeds = speedLog.read(),
            )
        }
        refreshModelInventory()
        settingsResult.warning?.let { _toasts.trySend(it) }
        historyResult.warning?.let { _toasts.trySend(it) }
        if (recoveredSpools > 0) {
            val noun = if (recoveredSpools == 1) "recording" else "recordings"
            _toasts.trySend("Recovered $recoveredSpools interrupted $noun")
        }

        worker.execute {
            configureEngine(settingsResult.settings)
        }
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

    fun startDictation(
        isNote: Boolean,
        callbacks: RecordingCallbacks,
    ) {
        val token = sessionGeneration.incrementAndGet()
        activeSessionToken.set(token)
        worker.execute {
            if (sessionGeneration.get() != token) {
                onMain { callbacks.onCancelled() }
                return@execute
            }
            if (activeSession != null) {
                onMain { callbacks.onFailed("Already recording") }
                return@execute
            }
            val currentModel = loadedModelName
            val rec = recognizer
            val detector = vad
            if (rec == null || detector == null || currentModel == null) {
                activeSessionToken.compareAndSet(token, 0L)
                val reason = when (val s = _state.value.status) {
                    is EngineStatus.Unavailable -> s.reason
                    is EngineStatus.Loading -> "${ModelCatalog.displayTitle(s.model)} is getting ready"
                    else -> "No speech model is ready"
                }
                onMain { callbacks.onFailed(reason) }
                return@execute
            }

            detector.reset()
            val spool = runCatching {
                unfinishedStore.startSpool(System.currentTimeMillis() / 1000L)
            }.getOrNull()
            val session = ActiveSession(token = token, isNote = isNote, callbacks = callbacks, spool = spool)
            activeSession = session
            val settings = _state.value.settings
            if (autoCleans(settings)) {
                session.early = EarlyClean(cleanExecutor) { text ->
                    TextTransformer.autoClean(settings.transform, text, settings.vocabulary)
                }
                // Connecting can take a second; do it while the user speaks.
                cleanExecutor.execute { TextTransformer.connectAhead(settings.transform) }
            }

            val started = audioRecorder.start(
                onSamples = { samples, loudness ->
                    _state.update { it.copy(level = loudness) }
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

            started.onSuccess {
                if (sessionGeneration.get() != token) {
                    audioRecorder.stopAndJoin()
                    session.spool?.discard()
                    activeSession = null
                    activeSessionToken.compareAndSet(token, 0L)
                    onMain { callbacks.onCancelled() }
                    return@execute
                }
                if (_state.value.settings.sounds) {
                    CuePlayer.play(Cue.START)
                }
                _state.update {
                    it.copy(
                        status = EngineStatus.Recording,
                        level = 0f,
                        livePreview = "",
                        recordingIsNote = isNote,
                    )
                }
            }.onFailure { err ->
                session.spool?.discard()
                activeSession = null
                activeSessionToken.compareAndSet(token, 0L)
                val msg = err.message ?: "Could not open the microphone"
                onMain { callbacks.onFailed(msg) }
            }
        }
    }

    fun stopDictation(overrideAsNote: Boolean = false) {
        val targetToken = activeSessionToken.getAndSet(0L)
        if (targetToken == 0L) return
        val stoppedAt = SystemClock.elapsedRealtime()
        // Non-blocking on UI thread: invalidate any queued start, stop AudioRecord immediately,
        // join capture off-thread, then post finishActiveSession to worker strictly after the final frame.
        val stopGen = sessionGeneration.incrementAndGet()
        audioRecorder.requestStop()
        stopExecutor.execute {
            if (sessionGeneration.get() == stopGen) {
                audioRecorder.stopAndJoin()
            }
            worker.execute {
                finishActiveSession(targetToken, overrideAsNote, stoppedAt)
            }
        }
    }

    fun cancelDictation() {
        val targetToken = activeSessionToken.getAndSet(0L)
        if (targetToken == 0L) return
        val stopGen = sessionGeneration.incrementAndGet()
        audioRecorder.requestStop()
        stopExecutor.execute {
            if (sessionGeneration.get() == stopGen) {
                audioRecorder.stopAndJoin()
            }
            worker.execute {
                val session = activeSession
                if (session == null || session.token != targetToken) return@execute
                audioRecorder.stopAndJoin()
                activeSession = null
                session.spool?.discard()
                if (_state.value.settings.sounds) {
                    CuePlayer.play(Cue.STOP)
                }
                _state.update {
                    it.copy(
                        status = readyOrUnavailableStatus(),
                        level = 0f,
                        livePreview = "",
                        recordingIsNote = false,
                    )
                }
                onMain { session.callbacks.onCancelled() }
                applyPendingReloadIfIdle()
            }
        }
    }

    private fun onAudioFrame(samples: FloatArray) {
        val session = activeSession ?: return
        val rec = recognizer ?: return
        val detector = vad ?: return

        val prevSamples = session.audio.totalSamples
        session.audio.append(samples)
        session.spool?.let { spool ->
            if (runCatching { spool.append(samples) }.isFailure) {
                spool.discard()
                session.spool = null
            }
        }
        detector.acceptWaveform(samples)
        decodeCompletedPhrases(session, rec, detector, livePreview = true)
        session.early?.hear(session.phrases.settled, ::tidy)
        if (LivePhrasePlanner.shouldDiscardDecodedAudio(session.audio.totalSamples)) {
            session.audio.discardBefore(session.phrases.openFrom)
        }
        if (session.audio.retainedSamples() > MAX_RETAINED_UNDECODED_SAMPLES) {
            session.audio.discardBefore(session.audio.totalSamples - MAX_RETAINED_UNDECODED_SAMPLES)
        }

        if (!session.stoppedByCap &&
            prevSamples < MAX_RECORDING_SAMPLES &&
            session.audio.totalSamples >= MAX_RECORDING_SAMPLES
        ) {
            session.stoppedByCap = true
            _toasts.trySend("Recording reached 60-minute limit and stopped")
            stopDictation(overrideAsNote = session.isNote)
        }
    }

    private fun onAudioFault(message: String) {
        val session = activeSession ?: return
        if (session.fault == null) {
            session.fault = "Microphone failed while recording: $message"
        }
        stopDictation(overrideAsNote = session.isNote)
    }

    private fun finishActiveSession(targetToken: Long, overrideAsNote: Boolean, stoppedAt: Long) {
        val session = activeSession
        if (session == null || session.token != targetToken) return
        audioRecorder.stopAndJoin()
        activeSession = null
        val isNote = session.isNote || overrideAsNote
        if (_state.value.settings.sounds) {
            CuePlayer.play(Cue.STOP)
        }
        _state.update {
            it.copy(
                status = EngineStatus.Transcribing,
                level = 0f,
                recordingIsNote = false,
            )
        }

        val decodingFrom = SystemClock.elapsedRealtime()
        val rec = recognizer
        val detector = vad
        val modelName = loadedModelName ?: _state.value.settings.model
        val totalSamples = session.audio.totalSamples
        val seconds = totalSamples.toFloat() / WavCodec.SAMPLE_RATE.toFloat()

        val result: Result<String> = when {
            session.fault != null -> Result.failure(IOException(session.fault))
            rec == null || detector == null -> Result.failure(IOException("No speech model is loaded"))
            else -> {
                runCatching {
                    detector.flush()
                    decodeCompletedPhrases(session, rec, detector, livePreview = false)
                    decodeTrailingQuietSpeech(session, rec)
                    session.decodeError?.let { throw IOException(it) }
                    session.phrases.text
                }
            }
        }

        result.onSuccess { raw ->
            val currentSettings = _state.value.settings
            val cleaningFrom = SystemClock.elapsedRealtime()
            val local = tidy(raw).trim()
            val cleaned = session.early?.finish(local) ?: Cleaned(local)
            if (session.early != null) reportCleanProblem(cleaned.problem)
            val displayText = cleaned.text.trim()
            val typingText = TextProcessor.forTyping(cleaned.text)

            _state.update {
                it.copy(
                    status = readyOrUnavailableStatus(),
                    livePreview = "",
                    lastDictationText = displayText.ifEmpty { it.lastDictationText },
                )
            }
            val outcome = DictationOutcome(
                text = displayText,
                typingText = typingText,
                seconds = seconds,
                model = modelName,
                isNote = isNote,
            )
            // Deliver text to the caller before disk I/O so typing/injection feels instant.
            onMain { session.callbacks.onFinished(outcome) }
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
            // Durations only: the words are private and never logged.
            Log.i("yawp", "$speed")

            val spoolToDiscard = session.spool
            session.spool = null
            val shouldSaveHistory = displayText.isNotEmpty() && (isNote || currentSettings.keep != Keep.NOTHING)
            val nowSec = System.currentTimeMillis() / 1000L
            settingsExecutor.execute {
                spoolToDiscard?.discard()
                runCatching { speedLog.add(speed) }
                    .onFailure { Log.w("yawp", "could not keep timings: ${it.message}") }
                _state.update { it.copy(speeds = speedLog.read()) }
                if (shouldSaveHistory) {
                    runCatching {
                        historyStore.add(
                            at = nowSec,
                            seconds = seconds,
                            model = modelName,
                            text = displayText,
                            starred = isNote,
                        )
                        historyStore.prune(currentSettings.keep, nowSec)
                    }
                    _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
                }
            }
        }.onFailure { err ->
            val spool = session.spool
            session.spool = null
            val savedPath = if (spool != null) {
                runCatching {
                    unfinishedStore.keepFromSpool(spool, System.currentTimeMillis() / 1000L)
                }.getOrNull() ?: keepUnfinishedAudio(session.audio.toFloatArray())
            } else {
                keepUnfinishedAudio(session.audio.toFloatArray())
            }
            val reason = err.message ?: "Could not transcribe recording"
            val userReason = if (savedPath != null) {
                "$reason. Audio kept under Unfinished recordings."
            } else {
                reason
            }
            _state.update {
                it.copy(
                    status = readyOrUnavailableStatus(),
                    livePreview = "",
                    unfinished = unfinishedStore.list(),
                )
            }
            onMain { session.callbacks.onFailed(userReason) }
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
            _state.update { it.copy(livePreview = preview) }
            onMain { session.callbacks.onLivePreview(preview) }
        }
    }

    private fun transcribeSlice(rec: OfflineRecognizer, samples: FloatArray): String {
        val stream = if (hotwords.isEmpty()) rec.createStream() else rec.createStream(hotwords)
        return try {
            stream.acceptWaveform(samples, WavCodec.SAMPLE_RATE)
            rec.decode(stream)
            rec.getResult(stream).text
        } finally {
            stream.release()
        }
    }

    private fun keepUnfinishedAudio(samples: FloatArray): File? {
        if (samples.size < UnfinishedStore.MIN_SAMPLES) return null
        return runCatching {
            unfinishedStore.keep(samples, System.currentTimeMillis() / 1000L)
        }.getOrNull()
    }

    fun retryUnfinished(recording: UnfinishedRecording) {
        worker.execute {
            if (activeSession != null) {
                _toasts.trySend("Wait for the current recording to finish")
                return@execute
            }
            val rec = recognizer
            val detector = vad
            val modelName = loadedModelName
            if (rec == null || detector == null || modelName == null) {
                _toasts.trySend("Load a speech model first")
                return@execute
            }
            _state.update { it.copy(status = EngineStatus.Transcribing) }
            runCatching {
                val samples = WavCodec.readWav16kMono(recording.file)
                val session = ActiveSession(isNote = true, callbacks = NoopCallbacks)
                if (samples.isNotEmpty() &&
                    samples.size <= JoinedPhrases.MAX_JOINED_SAMPLES
                ) {
                    if (LivePhrasePlanner.hasAudibleEnergy(samples)) {
                        session.phrases.decode(listOf(samples.size), samples.size, session::audible) { _, _ ->
                            transcribeSlice(rec, samples)
                        }
                    }
                } else {
                    detector.reset()
                    var offset = 0
                    val step = 1600
                    while (offset < samples.size) {
                        val count = minOf(step, samples.size - offset)
                        val chunk = samples.copyOfRange(offset, offset + count)
                        session.audio.append(chunk)
                        detector.acceptWaveform(chunk)
                        decodeCompletedPhrases(session, rec, detector, livePreview = false)
                        offset += count
                    }
                    detector.flush()
                    decodeCompletedPhrases(session, rec, detector, livePreview = false)
                    decodeTrailingQuietSpeech(session, rec)
                }
                session.decodeError?.let { throw IOException(it) }

                val tidied = tidy(session.phrases.text).trim()
                if (tidied.isNotEmpty()) {
                    historyStore.add(
                        at = recording.at,
                        seconds = samples.size.toFloat() / WavCodec.SAMPLE_RATE.toFloat(),
                        model = modelName,
                        text = tidied,
                        starred = true,
                    )
                    unfinishedStore.remove(recording.file)
                    _toasts.trySend("Recovered into history")
                } else {
                    unfinishedStore.remove(recording.file)
                    _toasts.trySend("Recording had no speech; removed")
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
        runCatching {
            unfinishedStore.remove(recording.file)
            _state.update { it.copy(unfinished = unfinishedStore.list()) }
        }.onFailure { e ->
            _toasts.trySend("Could not delete recording: ${e.message}")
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
        runCatching {
            if (historyStore.setStarred(id, starred)) {
                _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
            }
        }.onFailure { e ->
            _toasts.trySend("Couldn't update history: ${e.message}")
        }
    }

    fun removeHistory(id: Long): Dictation? = runCatching {
        val removed = historyStore.remove(id)
        if (removed != null) {
            _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
        }
        removed
    }.getOrNull()

    fun restoreHistory(item: Dictation) {
        runCatching {
            historyStore.restore(item)
            _state.update { it.copy(history = historyStore.itemsNewestFirst()) }
        }
    }

    fun clearHistory() {
        runCatching {
            historyStore.clear()
            _state.update { it.copy(history = emptyList()) }
            _toasts.trySend("History deleted")
        }.onFailure { e ->
            _toasts.trySend("Couldn't clear history: ${e.message}")
        }
    }

    fun downloadModel(name: String) {
        if (_state.value.downloads.isNotEmpty()) {
            _toasts.trySend("Wait for the current download to finish")
            return
        }
        val cancel = AtomicBoolean(false)
        synchronized(downloadCancels) {
            downloadCancels[name] = cancel
        }
        _state.update { state ->
            state.copy(
                downloads = state.downloads + (name to DownloadProgress(0L, 1L)),
                installErrors = state.installErrors - name,
            )
        }
        downloadExecutor.execute {
            var error: String? = null
            var lastProgressEmitMs = 0L
            var lastPhase: InstallPhase? = null
            try {
                installer.install(
                    name = name,
                    onProgress = { _, _ -> },
                    cancel = cancel,
                    onPhaseProgress = { phase, done, total ->
                        val nowMs = System.currentTimeMillis()
                        val phaseChanged = phase != lastPhase
                        if (phaseChanged || done >= total || nowMs - lastProgressEmitMs >= 100L) {
                            lastProgressEmitMs = nowMs
                            lastPhase = phase
                            _state.update { state ->
                                if (name in state.downloads) {
                                    state.copy(
                                        downloads = state.downloads + (
                                            name to DownloadProgress(done, total, phase)
                                            ),
                                    )
                                } else {
                                    state
                                }
                            }
                        }
                    },
                )
            } catch (_: InterruptedIOException) {
                error = null
            } catch (e: Exception) {
                error = e.message ?: "Download failed"
            } finally {
                synchronized(downloadCancels) {
                    downloadCancels.remove(name)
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
                if (activeSettings.model == name || _state.value.status is EngineStatus.Unavailable) {
                    if (activeSettings.model != name &&
                        !isModelInstalledAnywhere(activeSettings.model)
                    ) {
                        updateSettings { it.copy(model = name) }
                    } else {
                        worker.execute { configureEngine(_state.value.settings) }
                    }
                }
                _toasts.trySend("${ModelCatalog.displayTitle(name)} ready")
            }
        }
    }

    fun cancelDownload(name: String) {
        synchronized(downloadCancels) {
            downloadCancels[name]?.set(true)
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
                externalModelsDir?.let { ext ->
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
                if (folderName == ModelCatalog.DETECTOR_NAME ||
                    ModelCatalog.findCurated(folderName) != null
                ) {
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
                    copyTreeRecursive(resolver, treeUri, treeDocId, staging)
                    // Validate before moving into place (matches core/src/engine.rs).
                    ModelCatalog.resolveSpec(staging, _state.value.settings.threads)
                    if (destDir.exists()) destDir.deleteRecursively()
                    if (!staging.renameTo(destDir)) {
                        throw IOException("Cannot finalize imported model")
                    }
                } finally {
                    if (staging.exists()) staging.deleteRecursively()
                }

                // Ensure silero-vad is available for custom-only users.
                val hasVad = ModelCatalog.isInstalled(modelsDir, ModelCatalog.DETECTOR_NAME) ||
                    externalModelsDir?.let { ModelCatalog.isInstalled(it, ModelCatalog.DETECTOR_NAME) } == true
                var vadNote = ""
                if (!hasVad) {
                    runCatching {
                        installer.install(
                            name = ModelCatalog.DETECTOR_NAME,
                            onProgress = { _, _ -> },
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

    private fun copyTreeRecursive(
        resolver: android.content.ContentResolver,
        treeUri: Uri,
        parentDocId: String,
        destDir: File,
    ) {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        val cursor = resolver.query(childrenUri, projection, null, null, null) ?: return
        try {
            val idIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val nameIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            val mimeIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE)
            while (cursor.moveToNext()) {
                val docId = cursor.getString(idIdx)
                val name = cursor.getString(nameIdx) ?: continue
                if (name.contains('/') || name == "." || name == "..") continue
                val mime = cursor.getString(mimeIdx)
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    val subDir = File(destDir, name).also { it.mkdirs() }
                    copyTreeRecursive(resolver, treeUri, docId, subDir)
                } else {
                    val fileUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
                    val outFile = File(destDir, name)
                    resolver.openInputStream(fileUri)?.use { input ->
                        FileOutputStream(outFile).use { output ->
                            input.copyTo(output, bufferSize = 65_536)
                        }
                    } ?: throw IOException("Unreadable file $name")
                }
            }
        } finally {
            cursor.close()
        }
    }

    fun onTrimMemory(level: Int) {
        if (level >= ComponentCallbacks2.TRIM_MEMORY_COMPLETE) {
            worker.execute {
                if (activeSession == null && recognizer != null) {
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

    fun runPageIo(action: () -> Result<Unit>, onDone: (Result<Unit>) -> Unit = {}) {
        pageIoExecutor.execute {
            val result = runCatching { action().getOrThrow() }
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
            onResult(res)
        }
    }

    /**
     * Safety net matching `decode_trailing_audible` in `core/src/live.rs`: speech too quiet for the
     * detector, on its own or after louder phrases, is decoded rather than dropped.
     */
    private fun decodeTrailingQuietSpeech(session: ActiveSession, rec: OfflineRecognizer) {
        val from = session.phrases.decodedUntil
        val total = session.audio.totalSamples
        if (session.decodeError != null || total - from < WavCodec.SAMPLE_RATE) return
        try {
            session.phrases.decodeQuiet(total, session::audible) { start, end ->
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
        if (spec !is ResolvedModelSpec.Transducer) return ""
        loadedTokens = File(spec.tokensPath).readText()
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

    private fun tidy(raw: String): String {
        val settings = _state.value.settings
        return TextProcessor.tidyText(
            raw = raw,
            rules = settings.replacements,
            spokenCommands = settings.spokenCommands,
            dropFillers = settings.dropFillers,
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
            if (dir != null && File(dir, "kind").isFile) {
                installed.add(curated.name)
                sizes[curated.name] = ModelCatalog.diskUsage(dir)
            }
        }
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
                customModels = customs.values.sortedBy { c -> c.name },
            )
        }
    }

    private fun resolveModelDir(name: String): File? {
        if (!ModelCatalog.isValidModelName(name)) return null
        val internal = File(modelsDir, name)
        if (File(internal, "kind").isFile) return internal
        val external = externalModelsDir?.let { File(it, name) }
        if (external != null && File(external, "kind").isFile) return external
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
        if (recognizer != null &&
            vad != null &&
            loadedModelName == config.model &&
            loadedThreads == config.threads &&
            hotwords == Hotwords.from(config.vocabulary, loadedTokens)
        ) {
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

        // Release old native recognizer BEFORE allocating the next so both never sit in RAM.
        releaseEngine()
        _state.update { it.copy(status = EngineStatus.Loading(config.model)) }

        try {
            val modelDir = resolveModelDir(config.model)
                ?: throw IOException("${ModelCatalog.displayTitle(config.model)} isn't downloaded yet")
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
            val recConfig = SherpaConfigBuilder.buildRecognizerConfig(
                spec,
                piecesPath = File(modelDir, SherpaConfigBuilder.PIECES_FILENAME).absolutePath
                    .takeIf { hotwords.isNotEmpty() },
            )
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
            loadedModelName = config.model
            loadedThreads = config.threads
            loadedPauseSeconds = config.pauseSeconds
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

    private fun loadVad(pauseSeconds: Float): Vad {
        val internalVad = File(File(modelsDir, ModelCatalog.DETECTOR_NAME), ModelCatalog.DETECTOR_FILENAME)
        val externalVad = externalModelsDir?.let {
            File(File(it, ModelCatalog.DETECTOR_NAME), ModelCatalog.DETECTOR_FILENAME)
        }
        val vadFile = when {
            internalVad.isFile -> internalVad
            externalVad != null && externalVad.isFile -> externalVad
            else -> throw IOException("Voice detector (silero_vad.onnx) is missing; reinstall a model")
        }
        val rules = LivePhrasePlanner.PhraseRules(minPauseSeconds = pauseSeconds)
        val config = SherpaConfigBuilder.buildVadConfig(vadFile.absolutePath, rules)
        return Vad(config = config)
    }

    private fun releaseEngine() {
        runCatching { vad?.release() }
        vad = null
        runCatching { recognizer?.release() }
        recognizer = null
        loadedModelName = null
        loadedThreads = 0
        loadedPauseSeconds = 0f
        loadedTokens = ""
        hotwords = ""
    }

    private fun readyOrUnavailableStatus(): EngineStatus {
        val loaded = loadedModelName
        return if (recognizer != null && vad != null && loaded != null) {
            EngineStatus.Ready(loaded)
        } else {
            EngineStatus.Unavailable("No speech model is loaded")
        }
    }

    private object NoopCallbacks : RecordingCallbacks {
        override fun onLivePreview(previewText: String) = Unit
        override fun onFinished(outcome: DictationOutcome) = Unit
        override fun onCancelled() = Unit
        override fun onFailed(reason: String) = Unit
    }

    companion object {
        const val MAX_RECORDING_SAMPLES = WavCodec.SAMPLE_RATE * 3600 // 60 minutes
        private const val MAX_RETAINED_UNDECODED_SAMPLES = WavCodec.SAMPLE_RATE * 60
    }
}
