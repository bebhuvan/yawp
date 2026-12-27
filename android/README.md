# yawp for Android

Private, local voice keyboard (`InputMethodService`) and companion desk app for Android, sharing the design language (D27, D28, D32), live Silero VAD contiguous chunk decoding (D15), word replacements, SHA-256 model management (D5, D23, D34), and local JSONL history of `yawp`.

## Architecture

Because the host toolchain uses Arch Linux `rustc` without `rustup` Android stdlib targets, `android/` consumes the official SHA-256-pinned `sherpa-onnx` v2.0.3 Android AAR (`sherpa-onnx-static-link-onnxruntime-2.0.3.aar`, SHA-256 `7744a3a8f08f017d59c2d8ed8d9b700345561f5abe9f4e06dc6eaef3a0b977b4`) directly from the `engine/` package, matching the `core/src/engine.rs` model families and `core/src/live.rs` algorithm. Swapping to `yawp-core` over Rust JNI later only touches the `engine/` package.

### Modules & Packages (`io.github.bebhuvan.yawp`)

- `core/` — Pure JVM-testable domain logic mirroring `yawp-core`:
  - `TextProcessor.kt` (`forTyping` preserving newlines, `applySpokenCommands` for `new paragraph`/`new line`/`scratch that` + optional filler stripping, `replaceWords` with Indic virama/nukta/ZWJ preservation)
  - `Corrections.kt` (finds a corrected name in a page, to offer it for the vocabulary; D85)
  - `HistoryModels.kt` (`Dictation`, `HistoryQuery` + highlight ranges, `ExportFormat` + RFC 4180 CSV formula guard)
  - `ModelCatalog.kt` (SHA-256 pinned curated catalog from `assets.tsv`, custom model discovery & family detection)
  - `ChunkedAudioBuffer.kt` (1-second fixed chunks instead of a growing array)
  - `LivePhrasePlanner.kt` (VAD rules, the 0.25 s margin, audible-energy check for quiet speech)
  - `JoinedPhrases.kt` (decodes neighbouring phrases together until 8 s of speech settles; D43)
  - `Hotwords.kt` (the vocabulary terms Parakeet can spell, in the engine's form; D44)
  - `SoundAlike.kt` (writes a vocabulary name where the model spelled it another way that sounds the same; D86)
  - `WavCodec.kt` (16 kHz mono 16-bit PCM WAV read/write)
- `data/` — Private app storage & settings (`filesDir/yawp/`):
  - `SettingsStore.kt` (`settings.json` with validation and `.damaged` backup on parse/range error)
  - `HistoryStore.kt` (`history.jsonl` with append, atomic rewrite, `.damaged` quarantine, pruning)
  - `UnfinishedStore.kt` (`unfinished/*.wav` failed recording recovery + crash-safe 2 s streaming `.recording-*.pcm` spool recovery)
  - `PagesStore.kt` (plain-Markdown `.md` long-form Pages with one-level folders; default app storage or user-chosen SAF Obsidian/Syncthing folder)
  - `OpenPage.kt` (the file behind the page being edited: made with its first words, renamed by its title, never
    written over another app's changes; D62)
  - `PageEdits.kt` (where spoken words go in a page, and taking them back; D60)
  - `TextTransformer.kt` (on-demand BYOK OpenAI-compatible AI Polish client + 4 writer-focused presets, HTTPS-only except localhost)
  - `EarlyClean.kt` (cleans settled sentences while you are still speaking; D45)
  - `SpeedLog.kt` (`speed.jsonl`: how long the last 200 dictations kept you waiting, never any words; shown under Settings › Advanced › Speed; D46)
  - `ImportCheck.kt` (refuses a picked folder that is not a loadable model before copying it)
  - `ModelInstaller.kt` (HTTPS-only manual-redirect download, resuming a dropped or stopped download, SHA-256 verification of every file before it is unpacked or used, symlink/zip-slip refusal for `.tar.bz2`, atomic directory swap)
- `engine/` — Single-process speech runtime:
  - `SherpaConfigBuilder.kt` (maps all 8 `yawp-core` families: `parakeet`, `nemo_ctc`, `canary`, `cohere_transcribe`, `whisper`, `moonshine` v1/v2, `sense_voice`, `qwen3_asr`)
  - `MemoryGuard.kt` (`ActivityManager.MemoryInfo` + `/proc/meminfo` safety check before loading)
  - `AudioRecorder.kt` (16 kHz mono `AudioRecord`, RMS loudness, reads out the last buffered words after a stop)
  - `SessionGate.kt` (one dictation at a time; who may stop or cancel it, and what may be kept of it)
  - `CuePlayer.kt` (70 ms rising/falling E5/A5 sine cues via `AudioTrack`)
  - `YawpEngineCoordinator.kt` (single-threaded recognizer lifecycle, preload, warm-up decode, live Silero VAD decoding, a second hearing of long passages that come back nearly empty (D66), retry of unfinished WAVs, pending config queue, 60-minute recording limit)
- `ime/` — Android `InputMethodService`:
  - `YawpInputMethodService.kt` (Compose-hosted voice keyboard with `LifecycleOwner` + `SavedStateRegistryOwner`, tap-to-toggle or hold-to-talk, live `setComposingText` previews, batch `commitText` with trailing space, quick switch/space/backspace/enter controls)
- `ui/` — Jetpack Compose UI matching D55 (white, ink and one soft yellow):
  - `theme/YawpTheme.kt` (the colours, light and dark, and `Albert Sans`, the one typeface)
  - `components/Squiggle.kt` (the shape of the voice line, arithmetic only; the same rules as `linux/src/ui/squiggle.rs`) and `components/VoiceLine.kt`, which draws it
  - `components/SpeakButton.kt` (the round speak button; tap to keep going, hold to talk)
  - `components/SettingsRows.kt` (the settings language from D42: page header, link, switch, stepper and choice rows)
  - `screens/` (`DeskHistoryScreen`, `ListeningScreen` on the yellow page, `PreferencesScreen` as the one Settings page, `ModelsScreen`, `WordsScreen`, `PolishScreen`, `PagesScreen`, `AboutScreen`)

## Build & Verify

You need JDK 21 and the Android SDK with platform 36. Point `ANDROID_HOME` at the SDK, or write
`sdk.dir=/path/to/Sdk` in `android/local.properties`. The app is compiled with JDK 17, which Gradle
downloads by itself if it is not installed.

```bash
cd android
./scripts/fetch-engine          # Downloads & SHA-256 verifies sherpa-onnx AAR into app/libs/

# If the host has unreachable IPv6 routes, force IPv4 for Gradle wrapper/downloads:
export GRADLE_OPTS="-Djava.net.preferIPv4Stack=true"

./gradlew testDebugUnitTest --max-workers=2
./gradlew assembleDebug --max-workers=2
```

Resource limits are enforced in `gradle.properties` (`-Xmx2g`, `org.gradle.workers.max=2`, `org.gradle.parallel=false`).

### Release builds

- APK (direct install / GitHub Releases): `./gradlew assembleRelease --max-workers=2`
- App Bundle (Google Play Store): `./gradlew bundleRelease --max-workers=2`

Release builds target 64-bit ARM phones (`arm64-v8a`); 32-bit phones cannot install them. They are unsigned until you create
`android/keystore.properties`, which git ignores:

```properties
storeFile=/path/outside/the/repository/yawp-release.jks
storePassword=...
keyAlias=...
keyPassword=...
```

Keep the key and its passwords backed up: Android only updates an installed app with one signed by
the same key. For the same reason a release APK cannot replace a debug build. Uninstall the debug
build first, which **deletes its history, pages and settings**. Before that, export the history, and copy the text
of each page you want to keep into another app: the export leaves pages out.

## Privacy

- Speech is recognised on the phone. Audio is never sent anywhere.
- The network is used to download the models you pick (and the voice detector they all need) and, only if you
  set up an AI provider, to send it *text*: a page or selection when you tap Polish, or each dictation when
  Auto-clean is on.
- The yawp keyboard types dictations into password fields, and into fields that ask keyboards not to learn
  (private browsing), and keeps them nowhere: not in history, not as audio, not sent to Auto-clean.
- The floating mic refuses password fields. When an app hides the field from it, it only copies the words and
  keeps and sends nothing. But Android does not tell it which fields are private
  browsing. What you say there is treated like any other dictation: kept in history, and sent to
  Auto-clean if that is on. Use the yawp keyboard there instead.
- The provider's API key is stored as plain text in `settings.json` in the app's private storage,
  which other apps cannot read. If that file is ever damaged, a `settings.json.damaged` copy beside
  it holds the key too. Changing to another provider's address clears the key.

## Adding Custom or Indic Models

Place any `sherpa-onnx` offline model directory containing a `kind` file (`parakeet`, `nemo_ctc`, `canary`, `cohere_transcribe`, `whisper`, `moonshine`, `sense_voice`, or `qwen3_asr`) and optional `language` file into:
- In-app **Models → Import model folder…** (via Android file picker), or
- `Android/data/io.github.bebhuvan.yawp/files/models/<name>/` via `adb push`. File managers are generally
  kept out of `Android/data` on Android 11 and newer.

yawp's own models and the voice detector are never loaded from there, because only the ones it
downloaded itself have been checked. If a model of your own is there but the detector is not, yawp
downloads just the detector (under 1 MB).
