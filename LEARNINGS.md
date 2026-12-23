# Learnings

Things that were not obvious and cost time. Add to it when something surprises you.

## Tooling

- **OpenCode and the free Meta model.** The key added in the OpenCode web console shows up in the
  CLI as the `opencode/` provider: `opencode run -m opencode/muse-ember-1.1-free "..."`. The
  `opencode-go/` models need a separate Go subscription and fail with "subscription has ended".
- **Pipes hide failures.** `scripts/fetch ... | grep -v '#'` exited 0 although fetch failed. Any
  shell pipeline whose exit status matters needs `set -o pipefail`.
- **Do not edit a file a running script reads.** Changing `assets.tsv` while a fetch was running
  made the running script read half-old, half-new rows and refuse one.
- **`/tmp` is RAM on many desktops.** Staging a 1.6 GB model there filled the user's temp quota
  and ate memory. `scripts/fetch` now stages beside the destination, on the same disk.
- **Stopping a script does not stop its children.** Killing `scripts/fetch` left `tar` and
  `bzip2` decompressing a deleted archive for minutes. Find leftovers by parent PID and stop them
  by PID; `pkill -f PATTERN` also matches (and kills) the shell that runs it.
- **Benchmark on a quiet machine, one benchmark at a time.** Timings taken while other heavy work
  runs are only provisional; publish numbers from a run where `uptime` load is near zero. Two of our
  own experiments run at once also skew each other.
- **Record the power state with every published number, and read it correctly.** The development
  machine averaged 1.45 GHz of 3.8 GHz under load on the balanced profile. A USB-C port reporting
  "Discharging" was first misread as the laptop being on battery; the AC adapter's `online` file
  is the reliable signal, and `scripts/bench` now prints it.
- **`pgrep -f` in a wait loop matches the loop itself.** `until ! pgrep -f quick-clean` waited
  forever because its own command line contained the pattern. Match on the process name
  (`pgrep -x yawp`) or wait on a PID.
- **Use a sample to iterate, the full set to publish.** The full LibriSpeech test-clean (5.4 h)
  takes over half an hour per model on a laptop CPU; every tenth utterance answers most questions
  in a few minutes.

## Speech engine

- **`sherpa-onnx-sys` downloads native code at build time without a checksum.** It honours
  `SHERPA_ONNX_ARCHIVE_DIR`, which we point at a verified copy (DECISIONS.md D5).
- **A model newer than the engine fails quietly.** Cohere Transcribe 2 Nano loaded without error
  on sherpa-onnx 2.0.3, printed "Return an empty result" to stderr and produced empty text. A
  new model is only trusted after `scripts/bench` shows a sensible word error rate.
- **The first decode is slow.** ONNX Runtime does one-off setup on the first run, so the daemon
  and the benchmark both decode one throwaway clip before doing real work.
- **Voice detection decides where to cut, not what to keep.** Decoding only the detector's speech
  segments raised the word error rate by a quarter; quiet words fall below its threshold. Decoding
  contiguous chunks cut at its pauses recovered almost all of it (DECISIONS.md D15).
- **The fastest app is mostly the one that does less after the key is released.** Other apps
  spend 60 to 600 ms on fixed sleeps, clipboard settling, file writes and database writes before
  any text appears (DECISIONS.md D17). Measure the whole path, not just the model.
- **A desktop app can be tested on screen without touching the desktop.** `sway` with
  `WLR_BACKENDS=headless` and its own `XDG_RUNTIME_DIR` runs an invisible session; `grim`
  screenshots it and `wtype` types into it. Give the app sandboxed `XDG_CONFIG_HOME` and
  `XDG_DATA_HOME` so real settings and history are never read or changed.
- **A virtual keyboard's first key can vanish.** `wtype` dropped the first key of every run into a
  GTK 4 app until it paused 30 ms first (DECISIONS.md D24). The bug looked like a search-box bug
  until the same loss showed up on Escape and Ctrl+F.
- **An error shown only in a toast is an error nobody saw.** A model install that failed (the
  RAM-backed `/tmp` ran out of quota) left the screen exactly as before once the toast faded.
  Failures that change what the user should do next stay on screen until the next attempt.
- **Fresh releases can carry fresh advisories.** cargo-deny flagged serde_json 1.0.156, chosen for
  being the newest release over 7 days old, the day after the fix shipped. The audit is in the gate
  for exactly this; record why an advisory does not apply and when the fix becomes eligible.

- **Typing key by key can lose letters on a real desktop that passed every sandbox test.** On
  Hyprland, a 209-character dictation typed with `wtype` into Claude's window lost every "g" and
  "f"; history held the right text, so recognition was fine. The same `wtype` run into Chromium
  in headless sway typed every letter. Keep history as the record of what was heard, compare it
  with what arrived, and test typing on the owner's real compositor, not only in the sandbox.

- **Kill what you started before timing anything.** A stopped shell loop left its benchmark child
  running, which would have slowed the next run. Check `pgrep` and `uptime` before trusting a number.
- **`curl --upload-file -` connects before its input exists,** `--data @-` reads all of it first. That
  is how a request can overlap its connection with the last of the decoding.
- **A hosted model can vanish.** The default clean-up model began returning 404 and dictation
  quietly went uncleaned. Show every failure of an optional step at least once.

## Android & cross-platform reliability

- **Android 9+ blocks cleartext `http://127.0.0.1` and `http://[::1]` unless whitelisted.** With
  `targetSdk >= 28`, `<base-config cleartextTrafficPermitted="false" />` rejects loopback too; a
  `network_security_config.xml` permitting only `localhost`, `127.0.0.1`, `::1`, and `ip6-localhost`
  is required for local Ollama while keeping cleartext off everywhere else.
- **Compose `WindowRecomposer` only pauses its frame clock on `ON_STOP`, not `ON_PAUSE`.** In an
  `InputMethodService`, `onFinishInputView` must emit both `ON_PAUSE` and `ON_STOP` (and the IME
  `ComposeView` should use `DisposeOnDetachedFromWindow`), otherwise a resting `withFrameNanos`
  animation keeps waking `Choreographer` while the keyboard is hidden.
- **`InputMethodService.onDestroy` calls `onFinishInputView` after you destroyed the lifecycle.**
  Emitting `ON_PAUSE` on a `DESTROYED` `LifecycleRegistry` throws, so every switch away from the
  yawp keyboard crashed the whole process, and Android then left the floating mic's accessibility
  service marked as crashed and unresponsive. Step the lifecycle down only while it is active
  (`pauseAndStopIfActive`).
- **Keying `pointerInput` on changing UI state aborts hold-to-talk mid-gesture.** When pressing a
  button transitions `Ready -> Recording`, `pointerInput(status)` cancels `waitForUpOrCancellation`
  before release; key `pointerInput(Unit)` and read callbacks through `rememberUpdatedState`.
- **Android `onStartInput(..., restarting = true)` fires on the same field.** WebViews and Compose
  editors frequently restart input while composing text; only treat `onFinishInput()` or
  `restarting == false` as a field switch, and never call `clearComposingPreview()` after focus has
  already moved to the new field.
- **Read child pipes on a worker thread before waiting with a timeout.** Calling `read_to_end` on
  `wl-paste`'s stdout before `finish_with_timeout` blocks forever if the clipboard owner stalls;
  always drain bounded pipes off-thread and enforce the deadline on the child wait.
