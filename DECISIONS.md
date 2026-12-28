# Decisions

Numbered and append-only. A decision is changed by adding a new one that supersedes it, never by
editing history. Read this before proposing a change; do not relitigate a settled decision without
saying what new fact justifies it.

## D1. One Rust core, thin native shells per platform

`core/` holds everything platforms share: model loading, transcription, text tidying, scoring.
Each platform (`linux/` now, `android/` next) only captures audio, takes commands and inserts
text. Android will call the same core through JNI, so accuracy and speed are identical everywhere.

Rejected: Python (slow start, heavy runtime, hard to ship), Electron or Tauri (a browser engine for
a microphone button is the bloat this project exists to avoid), C++ (no memory safety for code
that runs all day with access to the keyboard).

## D2. Speech engine: sherpa-onnx

sherpa-onnx (Apache-2.0, k2-fsa) runs every model family we care about (Parakeet, Moonshine,
Whisper, Cohere Transcribe, Qwen3-ASR) on ONNX Runtime through one C API, ships Silero VAD,
and officially supports Android. One engine means one integration to get right, and switching
models is a data change, not a code change.

Rejected: whisper.cpp (Whisper only, and Whisper is slower and hallucinates on silence),
`parakeet-rs` / `transcribe-rs` (smaller, younger single-maintainer crates), raw ONNX Runtime
(we would re-implement feature extraction and decoding that sherpa-onnx already tests).

## D3. The default model is chosen by measurement, not reputation

`scripts/bench` reports word error rate, decode latency, speed and memory on public test sets.
Candidates and results are recorded in D13 onwards. A model becomes the default only by winning
there, on the hardware this project targets (ordinary laptop CPUs, no GPU).

## D4. Linux shape: a daemon that keeps the model loaded, controlled through a socket

`yawp daemon` loads the model once and waits. Hotkeys bound in the compositor run
`yawp start` / `stop` / `toggle` / `cancel`, which send one line over a Unix socket in
`$XDG_RUNTIME_DIR` (private to the user) and exit. No dictation ever waits for a model to load.
Commands are handled one at a time, in order, on one thread, so there are no races.

Rejected: reading `/dev/input` for global hotkeys (needs the `input` group, which can read every
keystroke: a keylogger's permission), the GlobalShortcuts portal (not every compositor supports it;
a compositor key binding works everywhere), loading the model per dictation (seconds of delay).

## D5. Every downloaded file is pinned by SHA-256, including the engine's native library

`assets.tsv` lists every third-party file with its checksum; `scripts/fetch` refuses anything
else. The `sherpa-onnx-sys` build script would otherwise download its native library at build time
without any check, so `.cargo/config.toml` points it at the copy `scripts/fetch` verified
(`SHERPA_ONNX_ARCHIVE_DIR`). If that copy is missing the build fails loudly instead of downloading.

## D6. Dependencies: few, exact, aged, audited

Two direct dependencies: `sherpa-onnx` (engine) and `cpal` (microphone). Versions are exact
(`=x.y.z`) and were at least seven days old when chosen; `Cargo.lock` is committed and every check
runs `--locked`. `cargo deny` fails the build on known vulnerabilities, unmaintained or yanked
crates, unknown sources, or licences outside the allow-list. Most crates in the lockfile are
build-time only (the engine's download machinery) and never ship in the binary; the binary links
33 crates. Developer tools (cargo-deny, shellcheck, gitleaks) are pinned in `mise.toml`.

## D7. Audio is captured at 16 kHz mono straight from PipeWire

The models expect 16 kHz mono. `cpal` (with its native PipeWire backend) asks the sound server for
exactly that, and PipeWire resamples with its own high-quality filters. yawp contains no
resampler, and `read_wav` refuses other rates rather than converting, so benchmarks never measure a
path the live app does not take.

## D8. Text is typed with `wtype` through the Wayland virtual-keyboard protocol

No clipboard is overwritten, no root access is needed, and it works in terminals, which a
paste-based approach does not (they use Ctrl+Shift+V). The daemon logs how long typing takes;
if `wtype` ever shows up as a meaningful share of latency, it is replaced by a native
implementation of the same protocol.

## D9. No configuration file

The only settings are the model and thread count, passed as flags to `yawp daemon` (in the
systemd unit). A config file would need a parser and a format to keep stable for two values.
Revisit when a third setting genuinely appears.

## D10. Privacy: no network at runtime, transcripts never stored or logged

yawp only touches the network in `scripts/fetch`. The daemon logs durations and character counts,
never text. Nothing is saved after it is typed.

## D11. One trailing space after each dictation

So back-to-back dictations read as separate words without the user typing a space. Silence types
nothing at all.

## D12. Cohere Transcribe 2 Nano waits for an engine release

The most accurate small model at time of writing (Open ASR English average 5.22% WER, Apache-2.0)
needs sherpa-onnx runtime support merged on 2026-12-12 and not yet released. Version 2.0.3
loads its files but returns empty text. Re-evaluate once a release containing that change is at
least seven days old.

## D13. First independent review (2026-12-13), and what was not changed

A read-only review by a different model (Meta Muse Ember 1.1, via OpenCode) raised 18 findings.
Fifteen were fixed: capped and timed-out socket reads, a 10-minute recording limit, every daemon
failure logged, an empty reply treated as failure, a lock so only one daemon runs (claimed before
the model loads), microphone failures ending the dictation, XDG paths that ignore empty or
relative values, text sent to `wtype` through stdin instead of the command line (other users can
read arguments in `/proc`), a `wtype` timeout, non-UTF-8 arguments refused instead of panicking,
atomic and locked installs in `scripts/fetch` with download timeouts, and three benchmark edge
cases. Three were answered instead:

- *Re-verify installed models on every fetch.* An install is now atomic, so a present `kind`
  file means the whole verified directory arrived; later tampering with one's own files is out of
  scope, and the engine fails loudly on a missing file.
- *Use a bounded lock-free queue for audio.* The unbounded channel never drops audio, which is the
  point: a dictation slower to decode than to speak still comes out whole. Memory is bounded by the
  recording limit, and a lock-free queue would need unsafe code or another dependency.
- *Type on a separate worker so the next recording can start during typing.* One thread handling
  commands in order is what makes the daemon free of races (D4); typing takes milliseconds and
  now has a timeout.

## D14. No true streaming model on CPU (yet)

NVIDIA's streaming Parakeet (`parakeet-unified-en-0.6b`, 560 ms chunks) loads in sherpa-onnx's
online recognizer and transcribes accurately, but on an Intel Core Ultra 7 155H it needed 28 s of
computation for 7.4 s of speech: about four times slower than real time, so it falls further behind
the longer one speaks. Live phrase decoding with an offline model (D15) gives most of the benefit
at a fraction of the cost. Revisit for GPU or NPU execution, or a lighter streaming model.

## D15. Live decoding: the detector chooses cut points, the model hears everything

While the user speaks, Silero VAD finds pauses (default 0.4 s), and the audio up to each finished
phrase plus a 0.25 s margin is decoded at once. Chunks are contiguous, so audio the detector judged
silent between phrases is still decoded; only silence after the last phrase is skipped.
Measured on every tenth LibriSpeech test-clean utterance (262 utterances, 32 min) with
`parakeet-110m`, laptop on mains power with other heavy work running:

| Variant | Word error rate | Wait after speech, median / p95 |
| --- | --- | --- |
| Whole utterance at the end | 2.68 % | 405 / 1077 ms |
| Detector's phrases only | 3.34 % | 129 / 501 ms |
| Phrases with margins | 2.94 % | 169 / 642 ms |
| **Contiguous chunks (chosen)** | **2.77 %** | **143 / 428 ms** |

Longer pauses (0.8 s, 1.2 s) changed the error rate by under 0.1 point and lengthened the wait,
so 0.4 s stays. Rejected: decoding only the detector's phrases (it drops quiet words), and
re-decoding a growing buffer on every pause (accurate, but its cost grows with the dictation).

## D16. Default model: Parakeet TDT 110M; Parakeet v2 0.6B for maximum accuracy

Same sample and machine, live decoding, 4 threads:

| Model | Word error rate | Wait after speech, median / p95 | Peak memory |
| --- | --- | --- | --- |
| `parakeet-110m` (default) | 2.77 % | 143 / 428 ms | 0.5 GB |
| `parakeet-v2` | 2.30 % | 481 / 1823 ms | 1.5 GB |

Speed is the product's promise, and 110M is three times faster for half a point of accuracy;
`--model parakeet-v2` is one flag away. `parakeet-v3` (25 European languages) is available for
non-English speech. Measured and removed: Moonshine base (4.62 % whole, less accurate and not
faster), streaming Parakeet (D14). Not yet measurable: Cohere Transcribe 2 Nano (D12). Four
decoder threads: 2 gave 4x real time, 4 gave 10x, 6 and 8 only 11x and 12x, 12 fell back to 4x
(efficiency cores and contention). These figures were taken on mains power, balanced power
profile, with other heavy work running (load average 5 to 30); they are to be re-measured on a
quiet machine for publication.

## D17. What three other dictation apps taught us (code read 2026-12-13, not run)

*The yawp column shows its first day. Since D33 it pastes through the clipboard too, and it has grown since.*

Read-only study of Handy (cjpais/Handy 0.10.3), Hex (anomalyco/hex) and Muesli (Muesli-HQ).
Their numbers come from their own repos and issues and were not reproduced here.

| | Handy | Hex | Muesli (Android) | yawp |
| --- | --- | --- | --- | --- |
| Code / crates | 66k lines, 855 crates, webview | 610k lines Rust, 880 crates | 14k Kotlin, prebuilt .so files | 1k lines, 33 runtime crates |
| Decoding | after key release unless the model streams | streaming model, chunks at 650 ms pauses | whole recording after stop; partials re-decode all audio every 4 s | chunks at 0.4 s pauses while speaking |
| Fixed delays after release | 60 ms paste sleep, WAV write and re-read, database write | 40-600 ms release tail, 250 ms modifier grace, 100 ms paste settle | full decode | none |
| Text insertion | clipboard + Shift+Insert, restored after 500 ms | clipboard + Ctrl+V, restored after 500 ms | IME commit | wtype types directly; clipboard untouched |
| Model idle unload | after 5 min by default | optional | no | never |
| `unsafe` in own code | 57 | about 1,100, lint allowed | n/a | 0, forbidden |
| Network | update check on by default | update check hourly | telemetry on by default | none |

Adopted or noted:
- Keep typing directly and leave the clipboard alone: both desktop apps paste through the clipboard
  and fight races, clipboard managers recording transcripts (Handy #2072), and restore delays.
- Hyprland merges modifiers still held from the hotkey into virtual-keyboard input (Hex waits for
  their release). yawp's README already advises a key without modifiers; a release wait may be
  needed if users bind chords.
- Hex keeps the microphone open for 450 ms of pre-roll. Not adopted: yawp opens the microphone only
  while recording, and an always-on microphone is a privacy cost the user did not choose.
- Both use the GPU (Vulkan); yawp is CPU only. To be measured, not assumed: Handy reports Vulkan
  about 30 % slower than CPU on some machines (#1884) and a 19x slower CPU fallback after a GPU hang
  (Hex #856). Hex #3698 reports a pure-Rust wgpu Parakeet 3.2x faster than ggml on the same model.
- Android (Muesli): one preloaded recognizer per process, memory checked before loading, a cap on
  recording length, audio kept in chunks rather than one growing buffer. Avoid re-decoding all
  audio for partial text.
- A pure-Rust engine (parakeet-rs on burn) would remove ONNX Runtime's C++ from yawp. It needs fp32
  models (about 4x the memory of int8); to be benchmarked against the current engine before choosing.

## D18. Keep ONNX Runtime; a pure-Rust engine is not yet fast enough

Measured 2026-12-13 on the first 30 utterances of the D15 sample (810 words), Parakeet TDT 0.6B v3,
whole-utterance decoding, same machine and scoring:

| Engine | Model files | Word error rate | Decode median / p95 | Speed | Peak memory |
| --- | --- | --- | --- | --- | --- |
| sherpa-onnx + ONNX Runtime (C++), 4 threads | int8, 0.6 GB | 3.09 % | 672 / 1906 ms | 11x | 1.6 GB |
| parakeet-rs 0.4.4 on burn 0.22 (pure Rust), 4 threads | fp32, 2.5 GB | 1.98 % | 1845 / 4393 ms | 4.5x | 2.7 GB |
| same, 8 threads | | 1.98 % | 1727 / 3851 ms | 5.0x | |

The pure-Rust engine would make yawp memory-safe throughout, but on this CPU it is 2.5x slower,
uses 1.7x the memory, and does not run the 110M default model. Speed is the product's promise, so
ONNX Runtime stays. Revisit when burn's CPU kernels improve or a GPU backend is measured. The
accuracy gap is the int8 quantisation, not the engine: worth measuring fp32 or int8 variants on
ONNX Runtime separately. 30 utterances is a small sample; the direction, not the decimals, is the
finding.

## D19. The app is native GTK 4 and libadwaita, not a web view

A window drawn by the desktop's own toolkit starts instantly, uses a fraction of a web view's
memory, needs one language, and gets keyboard navigation, screen readers, dark mode and font
scaling from the platform. The look is yawp's own (`linux/src/ui/style.css`), checked for WCAG AA
contrast. Targets GTK 4.14 and libadwaita 1.5, so it builds on every current distribution.
Rejected: Tauri or any web view (the old yawp, Handy: a browser engine, JavaScript, hundreds of
packages); iced (custom-drawn, weaker accessibility, about 300 crates with wgpu); egui (immediate
mode, not a native look); Qt (C++ bindings); Slint (licence terms).
New dependencies, all widely used and at least 7 days old:
- `gtk4`, `libadwaita`: the toolkit's official Rust bindings, maintained by GNOME.
- `gtk4-layer-shell`: the recording pill as an overlay that never takes keyboard focus; the
  platform has no other way to do this on wlroots desktops.
- `async-channel`: carries events from worker threads to the GTK main loop, as gtk-rs recommends.
- `serde`, `serde_json`: the settings and history files, and JSON export.
The whole project resolves to 280 crates (Handy: 855, Hex: 880).

## D20. One process: the service and, on request, the window (amends D4)

`yawp daemon` (the login service) and `yawp` (the launcher) both run the same thing: the
socket, the transcriber and a GTK application holding the event loop. `yawp daemon` shows no
window; `yawp` shows it, or, when yawp is already running, sends `show` over the socket and exits.
The socket's lock stays the only single-instance mechanism (the GTK application is NON_UNIQUE).
Closing the window destroys it to give its memory back; yawp keeps running for the shortcut. A
changed model, thread count or pause reloads the engine in place, freeing the old model first.
Rejected: a separate GUI process talking to the daemon, which would duplicate history and status
across two processes and need a richer protocol to stay in sync.

## D21. A settings file (supersedes D9)

The app has five settings (model, history length, recording pill, pause, threads), more than flags
on a service line can carry. They live in `$XDG_CONFIG_HOME/yawp/settings.json`, written in one
step. A missing file or field means the default; a file that cannot be read or holds out-of-range
values is reported and left untouched, never silently replaced.

## D22. History is kept, privately, for as long as the user chooses (amends D10)

Searching, starring, copying and exporting need the text. It is stored only on this computer, in
`$XDG_DATA_HOME/yawp/history.jsonl`, mode 0600: one JSON object per line, appended as dictations
finish, rewritten in one step when starring, deleting or pruning. The default keeps a month;
starred dictations are always kept; "Don't keep history" stores nothing. A damaged line never
loses the file: the original is copied aside and the readable lines are used. Logs still never
contain text, and the network is still only used to download what the user chooses.
Rejected: SQLite (a C library, a schema and migrations, for a few thousand short lines that are
searched in memory in well under a millisecond).
Two serde_json advisories (RUSTSEC-2026-0649 and -0650) are ignored in `deny.toml` until the fixed
1.0.157 is 7 days old on 2026-12-14: both need `RawValue`, which yawp never uses.

## D23. Models are installed by the app; scripts keep build inputs and datasets

The app downloads models from Preferences and `yawp fetch` (`linux/src/models.rs`) with the
rules `scripts/fetch` established: HTTPS only, SHA-256 from `assets.tsv` checked before use,
unpacked beside the destination and moved into place in one step, under the same lock. It drives
`curl`, `sha256sum` and `tar` as programs rather than linking HTTP, TLS and archive crates
(about 40 more crates, including C cryptography). `assets.tsv` gained a size column for progress.
A failed install keeps its reason on the model's row until the next try, not only in a toast.

## D24. wtype waits 30 ms before the first key (amends D8)

`wtype` creates a new virtual keyboard each run, and the focused app must load its key map before
the first key arrives; otherwise that key is lost. Seen with GTK 4 in a headless sway session:
every run dropped its first key, and a 30 ms pause fixed it. The pause costs 30 ms per dictation;
a native virtual-keyboard client that keeps one keyboard alive would remove it.

## D25. CI runs in a Debian 13 container

Ubuntu 24.04, the newest GitHub runner, does not package gtk4-layer-shell. Debian 13 (stable)
packages every library yawp links, and `rustup`, so Rust is installed without piping a script
into a shell. The image is pinned to a digest, like the actions.

## D26. Fixes from the first independent review (amends D21, D22)

A fresh-eyes review of the app (2026-12-13) found one way to lose a dictation and several ways to
mislead the user. What changed, and the rule each fix now follows:
- **A dictation that cannot be typed is still kept.** The text reaches the app whether or not
  `wtype` succeeds; the toast says it is in history (or that history is off).
- **Dictation starts only with a model ready.** Without one, `start` shows why and never opens
  the microphone. A settings change during a recording waits for it to end. A changed pause
  reloads only the voice detector, and settings must sit still for 0.6 s before the model
  reloads, so a spinner clicked five times reloads once.
- **Only failures the user caused by pressing the shortcut are shown.** A repeated `start`, a
  stray `stop` or an unknown command answers the client and logs, and no longer flashes an error
  pill while recording carries on. Deciding what a command does is a separate, tested function.
- **Damaged files are copied aside, never overwritten** (`NAME.damaged`, `-2`, …). A settings
  file that cannot be read is set aside before defaults take its place (D21 said it was "left
  untouched", but the first saved change would have replaced it). History is rewritten with its
  readable lines, so a line cut short by a crash cannot swallow the next dictation.
- **Model installs** stop on cancel at every step, put the old copy back if the final swap fails,
  sweep what interrupted runs left behind, refuse archives containing links, and run one at a
  time (other Download buttons are disabled meanwhile).
- **Smaller:** toasts and model rows show error text literally rather than as markup; export
  writes exactly the file the save dialog confirmed; "Start at login" records the installed path
  even after an upgrade replaced the running binary, escapes `$`, and flips back if it fails;
  switching the pill off hides it; problems raised while the window is closed wait for it to open.
Not changed: the transcriber's own reload logic needs real models and stays covered by the
sandbox run rather than unit tests.

## D27. The look: what you said, set like a page

The first design (a pink-to-lavender gradient card, a large microphone, a pulsing dot, a magenta
wordmark, a stats line, every dictation a shadowed floating card) was rejected by the owner as
generic. A second pass, plain white with a blue-violet accent and stock libadwaita controls, was
rejected as stock and bland. The owner pointed to Matter, Instapaper and Linear: an editorial
reading experience inside precise, quiet tools. The design is our own; nothing is copied.

- **Type carries the identity.** Dictations, day names, headlines and group titles are set in
  Newsreader (Production Type, SIL OFL 1.1), a serif drawn for reading on screens. System serifs
  (Liberation Serif, Noto Serif) were too plain. Everything else is the system sans at small,
  exact sizes. The font is the upright variable file only (452 KB,
  sha256 `8a08d13f…54d7c1`, from github.com/google/fonts `ofl/newsreader`). It is embedded in the
  binary, written to the private runtime folder at start and registered with
  `pango_font_map_add_font_file`; this is why the workspace names `pango` (already linked through
  GTK) with its `v1_56` feature, and why yawp now needs Pango 1.56 (Debian 13 ships 1.56.3). If
  loading fails, the system serif is used and the reason is logged.
- **Ink on white paper, one colour.** Warm neutral greys; on/off controls and the one action
  that matters are plain ink. Vermilion appears only for what is live (the voice line, the
  "Listening" status) and for stars. A softer vermilion says something failed. Blue-violet,
  green and indigo were considered; the owner chose near-monochrome with vermilion.
- **A real dark mode.** Warm black paper, soft white ink, vermilion lifted to glow.
- **No cards, no hero.** The history is a page: serif day headings with the date beside them,
  hairline rules between days, each dictation as reading text with a small time and length
  beneath it. Copy, star and delete appear on hover or focus. The app's state is one word beside
  the wordmark. A first run is a headline with a blinking vermilion text caret, not an
  illustration.
- **The recording pill is an ink capsule on any desktop**, with the voice drawn as one smooth
  stroke mirrored about its middle, tapered at both ends and faded toward older speech. It is
  redrawn every frame from readings gathered at a steady pace, so it flows rather than
  flickers, and it breathes slightly in silence. Waveform bars were rejected as the cliché of
  every voice app. Errors in the pill are two calm phrases: "Couldn't finish · Details in yawp".
- **The icon** is the same idea: a vermilion phrase of voice settling into a line of ink, on a
  white tile.
- **Contrast.** Every text colour pair meets WCAG AA (4.5:1) in both modes; icons and the newest
  part of the voice line meet 3:1. Older speech fades below that on purpose; it is decoration,
  and the state is also given in words.

Rejected: shipping our own symbolic icon set (it would need resources compiled at build time;
the platform's icons, coloured as quiet ink, are consistent), a second UI typeface (more
download and more to keep in step, for less gain than the reading serif), and rounded "pill"
buttons (soft and generic; buttons are 8 px squares of ink or hairline).

## D28. A soft coral, never blue (amends D27)

The owner asked for no blue anywhere and for "bright but soft" colour: coral, soft orange or soft
red, lovely without being loud. Vermilion (D27) is replaced by a coral family: `#ec6a4c` for stars
and the text caret on white (3.1:1), `#b84a33` for the few words that must be read on white
(5.2:1), `#ff8a6b` for the voice line on the ink pill and for everything coral in dark mode
(7.9:1), and a pale peach `#ffe6dc` behind search matches. Nothing in yawp's own styling is blue;
on/off controls stay ink. Rejected: a softer coral for text (fails 4.5:1 on white), and a second
accent colour for errors (an error is said in words; colour alone should not carry it).

## D29. Notes: a record button that saves instead of typing

The owner asked for hands-free recording and a record button in the window. Hands-free needed no
code: `yawp toggle` already existed and is now bound to a key. The button is new, and it cannot
simply start a dictation: when it is clicked, yawp's own window is in front, so typed text would
land in yawp itself. So the button sends a new command, `note`, through the same socket as the
hotkeys (one thread still owns the microphone). A note is never typed; its text goes into history,
starred, because starred items survive every history setting (a note exists nowhere else). Pressed
while a hotkey dictation is running, the button stops it and keeps it as a note, for the same
reason. The pill says "Saved". Rejected: a button that types after a delay (guesswork about
focus), and notes outside history (a second store to search and export).

## D30. Text is pasted, not typed (amends D8 and D24)

On the owner's Hyprland desktop, typing a dictation key by key with `wtype` lost letters: every
"g" and "f" of one 209-character dictation went missing, while history held the right text. It
also took 1.2 s, the largest part of the wait after speaking, which D8 named as the reason to
replace it. Now yawp saves what the clipboard and primary selection hold, puts the text on
both, presses Shift+Insert once with `wtype`, waits 250 ms, and puts the old contents back.
Shift+Insert pastes in GTK, Qt, browsers and Electron apps, and in terminals (from the primary
selection), which answers D8's objection that terminals paste with Ctrl+Shift+V. Checked in a
sandbox with Chromium and foot, including the restore.

Costs: `wl-clipboard` becomes a runtime dependency (packaged everywhere; without it yawp falls
back to typing); a clipboard manager may record dictations (they are already in yawp's history on
the same machine); a selection over 32 MiB is not restored. Rejected: finding which keys
Hyprland swallows (it varies with each dictation's letters, so a fix would be fragile), a
native virtual-keyboard client (same protocol, same risk), and `ydotool` (needs a root daemon).
Handy pastes the same way by default.

## D31. Five features from comparable apps, and what was left out

The owner asked what to borrow from Muesli, Handy and Hex without bloat. Taken:

- **Failed dictations keep their audio** (Muesli). When the microphone drops out or decoding
  fails, the audio is written to `unfinished/` (16-bit WAV, readable only by the user) and the
  error offers "Try again"; Preferences lists them too. A retry decodes with the model chosen now,
  phrase by phrase as live, and the text goes to history starred, like a note; the audio is then
  deleted. Under half a second is not kept. Audio of a dictation that worked is never kept: that
  would be a store of the user's voice for no reason.
- **Word replacements** (all three). Whole words or phrases, any case, punctuation around them
  kept, longest first; an empty replacement drops the word. A pure function in `core`, applied by
  the transcriber as each dictation finishes, so a change needs no model reload.
- **Microphone choice with fallback** (Handy, Hex). Stored by name; a chosen microphone that is
  not connected is replaced by the default for that dictation and stays chosen. Only input-only
  devices with a driver are listed: the sound server also offers speaker monitors and stand-ins.
- **Start and stop sounds** (Handy, Hex). Two 70 ms sine notes each, made in code (no sound files
  to ship or license), faded so they never click, quiet. On by default, since they matter most
  when the screen is out of sight.
- **Appearance** (Handy): match the desktop, light or dark, through libadwaita's colour scheme.

Left out: built-in LLM clean-up and cloud services (yawp is local and private; a text hook may
come later instead), meeting recording with system audio and speaker labels (a different, heavier
product), per-app profiles, pausing media while recording, statistics, and keeping audio of
every dictation.

## D32. The desk, a steadier pill, and an icon that says what yawp does (amends D27)

The owner found the D27 window still wrong: the name and status in the title bar looked weak and
the list of serif paragraphs looked plain. From three drawn options they chose a "desk". The top of
the window now holds the voice line and one serif sentence saying what yawp is doing: getting
ready, ready, listening (the line follows the microphone), writing, or what a first run or a
missing model needs. This replaces the status beside the name, the first-run page and the
missing-model notice. History below is set in the interface sans as plain rows ruled by hairlines,
with the time on the right; copy, star and delete take the time's place on hover or keyboard
focus, so the text keeps its full width. Days are small capitals. The title bar carries the app's
mark and "yawp" in the sans. `app.rs` passes microphone levels to the window as well as to the
pill (three lines).

The recording pill keeps one width in every state, fades in and out, crossfades its words, and
lets the line's colour drift between states; Typed (and Saved, D29 and D31) lays the line flat and draws a
small tick. The voice line is one module shared by the pill and the desk. Its height was tuned by
playing a real speech recording (the test file that ships with the model) through the app's own
events, never the live microphone.

The icon is a single keyboard key with a coral voice line on its face, on a warm paper tile: press,
speak, it types. The owner rejected twelve others, including a voice stroke settling into a line, a
serif "y" with a coral tail, a quotation mark and a pen-nib microphone, as generic or as being
about the name rather than what the app does. The icon is bundled into the binary and added to the
icon theme's search path, so the title bar's mark shows when yawp runs uninstalled; an installed
copy still wins.

Every text pair still meets WCAG AA: dim text 5.6:1 on white and 6.4:1 on dark, the coral
"Listening." headline 5.2:1 and 8.2:1, pill words 6.5:1 or more.

Rejected: a two-pane list and reader (more chrome for a list that is mostly short), conversation
bubbles (cliché, and dictations are not a chat), and keeping the status in the title bar (too
small to notice; the desk says it in a sentence).

## D33. Parallel clipboard paste and background restore (amends D30)

D30's paste path checked `wl-copy --version` on every dictation, saved and wrote the clipboard and
primary selections sequentially, and blocked the control thread for a 250 ms `SETTLE` sleep plus
two restore spawns before emitting `Event::Finished` or accepting the next hotkey. Now `wl-copy`
availability is cached once per process, clipboard and primary selection reads/writes run in
parallel, and restoration runs on a single persistent background thread coordinated by a generation
counter. If a second dictation pastes before the 250 ms restore fires, it cancels the pending
restore and reuses the user's original clipboard snapshot rather than reading back the previous
dictation.

## D34. Multi-family engine loader and user-added models (amends D2, D23)

Curated models in `assets.tsv` remain SHA-256 pinned and one-click downloadable, so default users
keep the same supply-chain guarantee. `core/src/engine.rs` now dispatches on `kind` across the
offline families already compiled into `sherpa-onnx` (`parakeet`/`nemo_transducer`, `nemo_ctc` for
IndicConformer, `canary` for Indic-Transcribe, `cohere_transcribe`, `whisper`, `moonshine` v1/v2,
and `sense_voice`) and accepts both `*.int8.onnx` and `*.onnx` weights plus an optional `language`
file. Any directory placed under `~/.local/share/yawp/models/<name>/` with a `kind` file is
discovered automatically in `yawp fetch` and Preferences › Models, removing model lock-in without
adding dependencies. `replace_words` in `core/src/text.rs` also preserves Indic virama/nukta/ZWJ
marks as word-internal characters rather than edge punctuation.

## D35. Crash-safe live spooling, quiet-speech fallback, and `paste-last` (amends D31)

Long dictations previously held their audio only in RAM until `End` failed, so a crash, OOM kill,
or compositor restart mid-recording lost the entire recording. `Transcriber` now streams 16-bit
PCM into `unfinished/.recording-<ts>.pcm` (`0600`), flushing every ~2 seconds off the audio thread
and deleting the spool immediately on clean finish or cancel. On startup, `unfinished::recover_spools`
wraps any leftover spool into a playable `.wav` in Unfinished recordings. `Live::finish` also falls
back to direct decoding when Silero VAD emits zero phrases on a recording ≥ 1 s that has audible
energy (RMS ≥ 0.005), preventing quiet speech from being silently dropped. `yawp paste-last` lets a
hotkey re-paste the last completed dictation if the wrong window was focused.

## D36. Plain-Markdown Pages, spoken commands, and on-demand BYOK/CLI Polish

Long-form writing (blog posts, daily journaling, book chapters) lives as plain `.md` files in a
configurable folder (`~/Documents/yawp` by default, or pointed directly at an Obsidian vault
subfolder for zero-plugin integration). One level of subdirectories maps directly to folders
(`Journal/`, `Blog/`, `Book/`). Recording a note while a Page is open appends directly to that page
as a new paragraph. Deterministic 0 ms spoken commands (`new paragraph`, `new line`, `scratch that`)
and an optional filler-word filter run in `core/src/text.rs`. On-demand AI Polish (`transform.rs`)
runs only when explicitly clicked on a Page (selection or whole page, with one-click Revert to raw)
through either one generic OpenAI-compatible HTTP endpoint (BYOK via `curl` with `0600` config so
API keys never appear in `/proc/cmdline`, supporting `$ENV_VAR` and localhost Ollama) or any local
CLI pipe (`stdin` -> `stdout`), with zero new Rust dependencies.

## D37. Android app and voice IME architecture (segregated under `android/`)

`android/` is a self-contained Kotlin + Jetpack Compose application and `InputMethodService`
voice keyboard (`io.github.bebhuvan.yawp`), kept separate from `linux/` and `core/`, at feature
parity with D33–D36 (multi-family models, crash-safe PCM spooling, quiet-speech fallback, spoken
commands, plain-Markdown Pages with optional SAF Obsidian/Syncthing folder, and on-demand BYOK
AI Polish).

- **Speech engine binding:** Because the build host runs Arch system `rustc` 1.100.1 without
  `rustup` Android cross-compilation targets (`aarch64-linux-android`), `android/` loads the
  official `sherpa-onnx` v2.0.3 Android library (`sherpa-onnx-static-link-onnxruntime-2.0.3.aar`,
  statically linked against ONNX Runtime, pinned by SHA-256 `7744a3a8f08f017d59c2d8ed8d9b700345561f5abe9f4e06dc6eaef3a0b977b4`).
  It exposes the exact same `OfflineRecognizer` model families (`parakeet`, `nemo_ctc`, `canary`,
  `cohere_transcribe`, `whisper`, `moonshine` v1/v2, `sense_voice`, `qwen3_asr`) and `SileroVad`
  C++ core as `core/src/engine.rs` and `core/src/live.rs`, and can be swapped to JNI over
  `yawp-core` later behind `SpeechEngine` without changing the UI, IME, or storage layers.
- **Process and memory discipline:** Companion UI and `YawpInputMethodService` share one process
  with a single preloaded `OfflineRecognizer` + `Vad`. Available memory (`ActivityManager.MemoryInfo`
  plus `/proc/meminfo`) is checked before loading, old native recognizers are explicitly released
  before loading a replacement, audio is captured at 16 kHz mono PCM16 into fixed 1-second
  chunks (capped at 10 minutes), and Silero VAD decodes contiguous chunks with a 0.25 s margin
  during speech (D15).
- **Direct IME insertion:** As phrases finish decoding, live composing text updates via
  `InputConnection.setComposingText`; on stop, whole-utterance word replacements and trailing
  space formatting run and `commitText` replaces the composing span in a batch edit. Dictations
  always reach private local history (`history.jsonl`) even if focus is lost, and failed
  recordings > 0.5 s are preserved as 16 kHz WAVs under `unfinished/` for recovery.
- **Zero bloat and supply-chain parity:** No OkHttp, Retrofit, SQLite/Room, or `material-icons-extended`.
  Downloads use HTTPS-only `HttpsURLConnection` (manual redirect validation, SHA-256 verification
  before unpacking `.tar.bz2` via `commons-compress` with symlink/traversal rejection), matching
  D5 and D23. UI follows D27/D28/D32 (editorial ink-on-paper, Newsreader serif + system sans,
  soft coral accent `#ec6a4c`/`#b84a33`/`#ff8a6b`, single mirrored voice line, zero blue).

## D38. White and neutral, the leaning cursor, and one speak button (amends D27, D28, D32)

The owner found the D27–D32 look unrefined and the keyboard-key icon childish, and asked for a
minimalist, lively design shaped by the language of voice typing. Both apps now share one system,
"said, then written":

- **Colour.** White paper with neutral greys (ink `#111111`, dim `#6b6b6b`, line `#e8e8e8`) and a
  contrasting near-black dark mode (`#0e0e0e`, ink `#f2f2f2`). The warm greys and warm black are
  gone: the owner judged the beige cliché. Coral stays the only colour and now means one thing,
  voice being heard. While yawp listens the page turns faintly coral (`heard` `#fff1eb`; dark
  `#1c1310`), on the phone's listening screen and on the desktop desk.
- **Type.** What you said is always set in Newsreader: dictation rows (desktop 17 px, phone
  18 sp), the desk headline and the live transcript (30 sp). Chrome stays system sans; times use
  tabular figures. Still no second bundled typeface (D27).
- **Words settle.** On the phone's listening screen the two newest words are coral
  (`#dd5b3a`, deep enough for 3:1 on the heard page), then rust, then dark rust, then ink, so
  speech visibly cools into text as more arrives.
- **Icon.** A text cursor (I-beam) leaning back mid-shout, three tapered coral strokes leaving it,
  on a white squircle tile: Whitman's "barbaric yawp" as an instrument for writing. A letter "y"
  was rejected as cliché; earlier drafts read as a face, smoke or a hand and were redrawn. The
  geometry is drawn once and generated into `dist/io.github.bebhuvan.Yawp.svg` and the Android
  vector drawables (adaptive, with a monochrome layer for themed icons).
- **Phone layout.** "Said" and "Pages" in the serif replace the title bar; dictations are reading
  text with a time line above, tap to copy, long-press for copy, star and delete. One round ink
  speak button sits where the thumb rests: tap to start and keep going, hold (350 ms or more) to
  talk until release. Starting a note opens a full-screen listening view with Discard, Done and the
  timer against the 10-minute cap (D37).
- **Voice keyboard.** A large speak area replaces the small dictate key and tints coral while
  listening; keys are borderless with 10 dp corners on a grey tray, Enter is the one ink key.
  Behaviour (pin, compact single-shot, cancel, undo, paste last) is unchanged.
- **Desktop.** Same palette and pill colours as the phone, rows no longer ruled by hairlines,
  rounder tool buttons; the hover-to-reveal row actions stay, since they suit a pointer.

Contrast (WCAG): dim text 5.3:1 on white and 6.8:1 on dark; coral text 5.5:1 on white and 5.0:1
on the heard page; heard-page secondary text 5.9:1 (7.5:1 dark); live words 3.4:1 at 30 sp (large
text, 3:1 required).

A bug found while building it: the speak button's touch handler restarted when a press started a
recording (the button's enabled state changed mid-press), so a hold never stopped on release. The
handler now survives the change; the press decision is a pure function with unit tests.

Rejected: beige or warm paper (cliché), a "y" monogram (cliché), a second typeface for chrome
(D27), and a separate microphone screen per press (the listening view only appears for notes taken
in the app; in other apps the keyboard listens in place).

## D39. The voice ribbon refined; the mark in the speak button; pills and one icon set (amends D38)

The owner asked whether the buttons, icons and voice line were clumsy or clichéd, and chose to keep
the ribbon ("a little cool and a little whimsical") but refine it. Both apps change together:

- **Ribbon.** At rest it is an even line that breathes, not a hairline with a drifting lump. Speech
  swells it, older speech quieter toward the left (`memory`), settling just before the newest end
  (`settle`); both ends finish in round caps, never points (`ends`). The line now sits under the
  words: below the live transcript on the phone, inside the speak area of the keyboard, and inside
  the desktop's listening card. The shape rules are pure functions with unit tests in both apps.
- **Speak button.** The app icon's mark (cursor and three coral strokes) on a plain ink circle,
  with no halo ring and no sound bars; it presses in slightly while held. "Hold to talk".
- **Buttons.** Pills. The secondary button is a soft grey fill instead of a hairline outline; small
  actions are words with a hairline underline (the unfinished-recording line is now one quiet row:
  "Transcribe", "Delete"). The listening screen ends with a matched pair, "Discard" and "Done".
- **Icons.** One set on a 24-unit grid, 1.7 stroke, round caps and joins; unused icons removed and
  the three-dot menu replaced by two uneven lines. The keyboard's pin is a quiet toggle, not an ink
  circle, and its status row loses the dot.

Rejected: replacing the ribbon with a listening cursor (round 2; the owner preferred the ribbon),
bars of any kind (D27), and a coloured or haloed speak button (too loud beside reading text).

## D40. The floating capsule becomes a small ribbon pill (amends D38, D39)

On a real phone the floating listening bar was 312 by 80 dp: a "Listening" label, a cancel button
and a large coral "Done" over a 24 dp hairline of ribbon, covering the app being typed into. The
owner asked whether it was too big, comparing it with Wispr Flow's bubble. Now:

- **Waiting:** the yawp mark on a 44 dp ink circle at the screen edge (was a microphone glyph).
- **Listening:** a 44 dp-tall ink pill, mostly ribbon (108 dp wide). Tapping the pill finishes;
  a small × on its left discards. No label (the user just started it, and Android shows its own
  microphone indicator) and no Done button.
- **Writing and done:** the ribbon turns white and swells, then settles and draws its tick.
- **Notices** ("Didn't catch that", "Copied — tap paste") take the ribbon's place in the pill.
- The pill grows from where the bubble sits, toward the middle of the screen, so it never jumps
  and never runs off an edge (`capsulePlacement`, a pure function with tests). It keeps the
  bubble's row because both are 44 dp tall.

Rejected: the live transcript in the pill (it doubled the pill's height for words that arrive in the
field moments later) and a light pill in light apps (the ink pill reads as yawp's in any app, as on
the desktop).

## D41. The phone measures loudness in decibels; the pill opens only for its own dictation

Found on the owner's phone: (1) the floating pill opened over yawp's own listening screen, because
it expanded for any recording the engine was making, including notes and keyboard dictation. It now
opens only for dictation the capsule started, or to show how that one ended (`capsuleExpandedFor`).
(2) The ribbon barely moved with speech. The level was RMS × 8, tuned on desktop microphones; a phone
records ordinary speech at an RMS of about 0.005 to 0.05, so talking reached only 0.04 to 0.4 of the
scale. The phone now maps -55 to -15 dBFS onto 0 to 1 (`loudnessFromRms`), which follows how loud
speech sounds. The desktop keeps RMS × 8 until it is seen with a real voice.

Rejected: an automatic gain that learns each microphone's range (more moving parts than a fixed
decibel window needs, and it would make the ribbon swell in silence).

## D42. One design across the phone app: Settings, the recording screen, no stock menus (amends D38)

The owner asked to carry the design across the whole app after finding the header menu and the
recording screen weak. An audit of every screen found the same faults everywhere: each page named
twice (a bar title, then the same words as a heading), a grey button at the end of most rows,
heavy stock switches and menus, and plumbing in the labels ("BYOK", "Accessibility service",
"parakeet-110m").

- **Settings.** The header's lines open one Settings page; the dropdown is gone. Rows are the thing
  you tap and say what they are set to ("Parakeet Fast, on this phone"); groups are small capitals
  like the days in the list; no rules between rows; a small ink switch; choices as pills.
  `components/SettingsRows.kt` holds these, and every page uses `YawpPageHeader` (back, then the
  name once in the serif).
- **Starred** is a star in the header that fills coral, so a filtered list is always visible.
  Export lives where you choose what to export: "Export these" on a starred or searched list,
  "Export all" in Settings.
- **Recording a note** stays on the white page. Words arrive at the top in the serif, at most half
  of them coral (a two-word phrase was all coral and read as an error); the finish button takes the
  exact place of the speak button, with the ribbon above it and Discard and the timer beside it.
  The 10-minute limit is shown only in its last minute. Back finishes the note and keeps the words:
  before, Back closed the app and left the recording running unseen.
- **Pages** shares the home screen's "Said Pages" tabs. A long press on a dictation shows Copy,
  Star and Delete as words under it, not a floating menu.

Rejected: a bottom sheet for Settings (too many settings for a sheet; a page scrolls and is
reached the same way), and keeping the coral page while recording (the tint coloured everything,
so it meant nothing).

## D43. Neighbouring phrases are decoded together until 8 s settles (amends D15)

With Parakeet Accurate the wait after speaking was about 1.5 s, because both apps threw away the
phrases decoded while the user spoke and decoded the whole recording again (up to 30 s) at the
end. That had been added because phrases decoded alone end sentences at every pause for thought.

Now each new phrase is decoded together with the ones before it. Once that passage spans 8 s its
text settles and a new one starts, so little is left at the end and the model still hears across
pauses. A range never exceeds 30 s; a longer silence is cut off and decoded only if audible.

`parakeet-v2`, 4 threads, laptop on mains, 2,087 words of LibriSpeech in 1,212 words of ordinary
and 875 words of hesitant speech (pauses put inside sentences). One other job was using a core
during the first rows, so differences under about 100 ms mean nothing, and neither do a few errors.

| Joined up to, pause | Errors, ordinary + hesitant | Median wait, ordinary / hesitant | p95 |
| --- | --- | --- | --- |
| 12 s, 0.8 s | 15 + 9 | 828 / 1185 ms | 1743 / 1557 ms |
| **8 s, 0.8 s (chosen)** | **15 + 8** | **732 / 553 ms** | **1648 / 1281 ms** |
| 8 s, 0.4 s | 18 + 10 | 601 / 512 ms | 973 / 1383 ms |
| 6 s, 0.4 s | 18 + 11 | 500 / 545 ms | 905 / 1335 ms |
| Not joined, 0.4 s | 14 + 12 | 381 / 462 ms | 952 / 1068 ms |

On a larger set (2,343 words) the old whole-recording decode made 39 errors with waits of 1354 and
1221 ms, and phrases on their own at 0.4 s made 45; there, on hesitant speech, unjoined phrases
gave 36 sentence endings where the whole recording gave 15, and joining (up to 12 s) gave 22. Word
error rate does not count those false full stops, which is why "not joined" was not chosen though
it is fastest.

These are audiobook voices on a laptop. The default is to be checked on the owner's voice
(`scripts/voice-test`) and phone (Settings › Advanced › Speed). Known limits: a quiet last word
under 1 s that the detector misses is dropped, as decoding every short tail would bring the wait
back; and many short phrases on a slow phone cost repeated work, which shows as `queued ms`.

## D44. Parakeet listens for the personal vocabulary

Names were fixed only by Auto-clean, afterwards and only online. The vocabulary now also biases the
decoder (sherpa-onnx hotwords, beam of 4, score 1.5). In a test with 30 mostly Indian names that
were never spoken, none was typed by mistake; when the missed words were listed, 3 of 4 were
recovered. It makes decoding about a third slower, only when there is a vocabulary. Terms the model
has no letters for (Devanagari, for example) are left out. A score of 3 was no more accurate and
slower. If its word-piece file cannot be written, yawp says so and dictates without it.

How much it helps with Indian names in an Indian accent is not measured yet: that is what
`voice-test/` is for.

## D45. Auto-clean starts while you speak, gives up sooner and says when it failed

- Whole sentences that can no longer change are sent while the user is still speaking, and the
  connection is opened before the text is ready (now and then connecting alone took a second).
- The wait is capped at 2.5 s plus 5 ms a character, at most 6 s. Parts overlap, so there is one
  wait, not several. A part that fails is typed as heard, and the reason is shown once.
- `google/gemini-2.5-flash`, the default, was withdrawn from OpenRouter, and the failure was silent.
  The default is now `deepseek/deepseek-v4.1-flash`, and settings still holding the old one move to
  it. It has not been compared with other models yet.

The cost: a dictation cancelled, or taken back with "scratch that", after about 8 s of speech may
already have been sent to the provider the user chose. The setting says so. Rejected: sending
nothing until the end, which keeps that promise but makes long dictations wait for all of it.

## D46. The phone measures its own waits

The last 200 dictations' durations (work queued, decoding, cleaning) are kept in the app's private
`speed.jsonl`, shown in Settings and copied on a tap. Never any words; nothing is sent anywhere.

## D47. On the owner's phone: joined decoding halves the usual wait (measures D43 and D44)

Pixel 9 Pro XL, `parakeet-v2`, 4 threads, screen lit, 22 of the D43 recordings (1,217 words),
decoded by the app's own classes with audio arriving at its real pace and decoding taking the time it
took. Run in this order, without rests; the phone was warm by the end (thermal status 1), so later
rows are, if anything, too slow.

| Method, pause | Median wait | 9 in 10 within | Errors | Sentence endings |
| --- | --- | --- | --- | --- |
| Whole recording again (before), 0.4 s | 1800 ms | 3275 ms | 19 | 48 |
| **Joined up to 8 s, 0.4 s (this phone's setting)** | **859 ms** | 2684 ms | 13 | 55 |
| Joined up to 8 s, 0.8 s | 1149 ms | 2668 ms | 17 | 49 |
| Not joined, 0.4 s | 589 ms | 1471 ms | 15 | 70 |
| Joined up to 8 s, 0.4 s, 8-term vocabulary | 1383 ms | 2987 ms | 12 | 57 |

Three threads were no faster at the median (897 ms), so 4 stays. A shorter
first run on 9 recordings, with the phone cooler, gave 1150 ms before and 596 ms joined: faster in
both, the same halving. The slowest tenth is still far from the goal of 0.7 s.

## D48. A long phrase is not joined to an already long passage (amends D43)

The slowest waits came from joining: 7 s already decoded plus a new 9 s phrase meant decoding 16 s at
the end. Now, when the joined passage would pass 12 s (one and a half times the 8 s), the earlier part
settles first. Measured by how many seconds of audio are left to decode, which other work on the machine
cannot distort (`parakeet-v2`, 0.4 s pause, 875 words of hesitant speech):

| Longest join | Errors | Left to decode, median | 95th percentile | Sentence endings |
| --- | --- | --- | --- | --- |
| No limit but 30 s (before) | 10 | 6.5 s | 17.3 s | 29 |
| **12 s (chosen)** | 10 | 6.5 s | 12.4 s | 32 |
| 10 s | 9 | 6.0 s | 12.4 s | 37 |

On 1,212 words of ordinary speech it changed nothing: 18 errors and 58 sentence endings either way, and 13.1 s
instead of 13.2 s left at the 95th percentile. The gain is for people who pause while they think.

Rejected: cutting long unbroken speech earlier than 25 s. It changed nothing in the recordings traced, because even
practised readers pause every 5 to 9 s. The waits themselves are to be timed again on a quiet machine;
the published ones are from D43 and D47, before this change.

## D49. Text is typed by a thread of its own, so the next dictation can start at once

Pressing the shortcut while the last dictation was still being decoded, cleaned or pasted used to wait, and
what was said meanwhile was lost. The control thread now only opens and closes the microphone; finished texts are
typed in order by a delivery thread. The pill then shows the new recording, not news of the old one.

## D50. Words are never lost quietly

An audit before release found ways to lose text. Now, on both apps where they apply:

- A paste that fails leaves the text on the clipboard and says so. A note that cannot be saved goes there too.
- An Auto-clean reply that was cut off, or is under 40 % of a text longer than 80 characters, is refused and
  the words are typed as heard. Control characters, and line breaks nobody spoke, are removed from replies.
- Three seconds or more of speech that decode to nothing are kept as an unfinished recording.
- Closing a microphone chosen by name is no longer mistaken for losing it. That had made every dictation
  with a chosen microphone fail.
- With the window closed, problems are shown as desktop notifications. They are not logged, because a
  provider's error can quote the text.
- Android: audio is deleted only after its text is saved, and dictation into password and private-browsing
  fields is typed and kept nowhere (by the keyboard only: D53).

Rejected: storing the heard text beside the cleaned text. It would be the full answer to a bad clean-up, but it
changes the history format in both apps; it can follow.

## D51. One binary for shortcuts, one copy of the socket code

`yawp-ctl` is the program to bind to keys: it starts at once, while `yawp` first loads GTK and the engine. Both,
and the app itself, use the socket code in `ctl/`, which was written twice before.

## D52. The rewrite replaces the old yawp, as 1.0.0

The public repository `bebhuvan/yawp` holds an unrelated earlier app, up to 0.3.0. The rewrite is
published in the same place, so existing links keep working, and starts at 1.0.0 so nobody mistakes it for an
update of the old one. Linux releases are built by CI from a tag, as a draft; the Android app is signed on the
owner's computer, because the key must never be on a server. Rejected: a new repository, which would leave
two apps with one name.

Android's recording limit is 60 minutes, not the 10 written in D37, D38 and D42; Linux stays at 10, because
there a lost key release is the likely cause of a long recording.

## D53. What the reviews before release changed (amends D33, D49, D50)

Two reviewers who had not written the code read it before publication. On Linux:

- Polish crashed the app whenever it succeeded, and so could a note added to a page that had been changed
  elsewhere. Both came from borrowing a value while changing it; the counters involved can no longer be borrowed.
- A recording that cannot be saved (a full disk) stays as raw audio and becomes a normal unfinished recording at
  the next start. Trying a recording again no longer deletes it when no words are recognised.
- The automatic stop (time limit, failed microphone) names the recording it means, so it cannot end a later one.
  A recording that began while its model was failing to load is stopped at once and kept.
- The clipboard is saved just before pasting, not when the key is released (D33's head start). It costs two
  quick reads of the clipboard, and what you copy while yawp is still writing survives.
- A voice note is added to the open page through the editor, so it meets the same protection from outside changes.
- The archive carries the licence texts of all it contains, generated by `scripts/notices`. Rejected: `cargo-about`,
  one more tool to trust for what a short script does.
- The release is built without permission to write to the repository; a second job, which runs no code of ours,
  makes the draft.

On Android:

- The floating mic refuses password fields but cannot recognise private browsing, because Android does not tell
  it; the app and README now say so instead of promising otherwise. Rejected: a list of browsers, which would
  always be incomplete.
- Cancel works until the words are given out. Before that nothing is typed, copied or saved, and nothing more is
  sent to Auto-clean. One lock decides between cancelling and typing.
- News of one dictation can no longer clear the next one's stop button, which left the microphone on.
- Leaving the app or a page finishes the recording made there and keeps the words. Rotating does not stop it.
- Speech that decodes to nothing is kept as on Linux, never for a private dictation. Trying a long recording
  again reads it in pieces, because an hour at once does not fit in memory.
- Deleting the history also deletes the copies set aside when a damaged history file was repaired.
- A model without the voice detector fetches that one small file by itself instead of only complaining.

## D54. The site is one page of plain files in `docs/`

HTML, a stylesheet, the typeface (cut to Latin letters) and two pictures of the app; no scripts, no build and nothing
loaded from elsewhere, which its Content-Security-Policy enforces. It uses the app's colours, typeface and voice
ribbon. The app's picture shows invented dictations. Rejected: Astro, which would add a build and its dependencies
for a single page.

## D55. Squiggle: a line that loops as you speak, in one soft yellow (amends D27, D28, D32, D38, D39, D40, D42)

The owner found the look dull and asked for something minimal, refined and lively that suits a silly name. From
four directions, then four pictures for sound, they chose handwriting: a pen writes loops while you speak. Both apps
change together; a private canvas holds the drawings.

- **The squiggle.** The pen stands near the right edge and what it wrote slides left. Louder speech makes bigger
  loops, quiet leaves a ripple, and stopping lays the line flat. Each loop keeps one loudness, or it comes out
  blotted. It leans forward and is heavier going down, as a pen writes. While the model writes, one loop runs along
  the line; at rest a single loop is left. The geometry is `squiggle.rs` and `Squiggle.kt`, the same rules with the
  same tests, because the two apps share no code (D37).
  Only the resting loop differs: beside the button on the desktop, above it on the phone. It stops redrawing when still, and keeps still when the
  system's animations are off.
- **Mark.** That single loop, in ink on yellow. `dist/mark.py` draws every icon from one path, so they cannot drift.
- **Colour.** White, warm ink `#1f1c15`, a soft yellow `#ffe88f` for what listens or is switched on, and a stronger
  one `#ffd04a` for the icon and stars. Yellow on white is far below 3:1, so it never carries a meaning alone: ink
  sits on it, and a star's dot has a darker edge. Warnings use `#7d5c00` (6.2:1 on white). In the dark the yellow
  moves from the page to the line. Every other text pair stays above WCAG AA's 4.5:1.
- **Listening** turns the page yellow, edge to edge, reversing D42's white page. D42 had left a pink page because the
  tint muddied the coloured words; here all words are ink, and only the newest, which may still change, are quieter.
- **One typeface**, Albert Sans (SIL OFL 1.1), replaces Newsreader and the system sans in both apps. The embedded
  file (67 KB, sha256 `78a368ea…c49159f1`, version 1.025) is Google Fonts' Latin subset converted from WOFF2 to
  TrueType. Letters outside it, such as ž, ₹ and all Indian scripts, are drawn in the system's font.
- **Words.** Playful where nothing is at stake ("Go on, say something.", "You never said that.", "Lose the ums"),
  plain where something is: errors, privacy, deletion and recordings that are not written yet.
- **Phone.** Home is the list and one button. Pages is a word in the header instead of a tab, Starred moved into
  search, and one card asks for whatever is still missing. The first screen has only the invitation and the button.
- **Desktop.** The record button moved from the header into the listening area, where you look.

Fixed on the way: on the phone the page of a note vanished on stopping, because the state forgot it was a note.

Rejected: rings for the sound (the owner disliked them), a looping ribbon, a bouncing "a" and growing quotation marks;
soft orange as the accent (closer to the old coral, and duller beside ink); a yellow page in the dark, which glares; a
letter "y" as the mark (D32). The website still has the old look, a separate piece of work.

## D56. The record button wears a microphone, not the mark (amends D55)

After using it the owner said the button did not look like a recording button. The loop is yawp's logo, and a logo
does not say "press and speak". The button now has a microphone, drawn by `dist/mark.py` with the stop square's lean
and turning into that square while yawp listens. The same goes for the small button on a page. The loop stays where
it means yawp: the app icon, About, notifications and the floating button, which sits beside other keyboards' own
microphones. Rejected: the round record dot, which looked like an eye on yellow, and like a choice button with a ring.

The owner also found Pages awkwardly placed on the desktop, where it floated beside the name. It now stands at the
right with search, stars and the menu, as on the phone.

## D57. The website takes the new design, and the download is tried on fresh systems (amends D54, D55)

- **Site.** Still one page of plain files with no scripts. It opens like the app while it listens: yellow by day, the
  line yellow by night. The big squiggle is an SVG path from `squiggle.rs`, fed an invented sentence, and is written
  once when the page opens unless the visitor has asked for less motion. The typeface is the apps' Albert Sans, so
  Newsreader is gone. The pictures are the real apps with invented history; the phone's words are a line
  of Hawthorne's, from the test recording that comes with the model. `preview.png` is what a shared link shows.
- **Trying the download.** Tests that build and run on the same machine cannot see a missing library. `scripts/try-download`
  follows the README on a machine that has never had yawp, using only the packages listed there, and a release is not
  drafted unless it passes on Debian and Arch. The first tries found that the release build could not install Rust, and
  that the lists lacked `bzip2`, `alsa-lib` and the packages that draw icons; the last showed only in the picture it
  leaves, so look at it. It fetches a speech model, so it runs only for a release or when asked, not on every push. Not
  covered: a real microphone, typing into another window, and desktops other than Sway.

## D58. The published accuracy is the larger sample's, for both models (amends D43)

The site said 1 word in 80 wrong: true of 1,212 words with Parakeet Accurate, but the kindest figure we had, and not the
default model's. It now gives the 262 recordings of `LIVE=1 EVERY=10 scripts/bench librispeech-test-clean`, measured
again on 2026-12-24 with the release code, load average 0.4 at the start:

| Model | Errors | Median wait | 95th percentile | Longest | Speed |
| --- | --- | --- | --- | --- | --- |
| `parakeet-110m` | 148 of 5,481 (2.70 %) | 137 ms | 336 ms | 459 ms | 36x |
| `parakeet-v2` | 124 of 5,481 (2.26 %) | 463 ms | 1015 ms | 2096 ms | 12x |

These replace the figures D16 wanted measured again on a quiet machine. Its choice of default stands.

## D59. The website ends on the line the name comes from (amends D57)

"I sound my barbaric yawp over the roofs of the world" (Whitman, *Song of Myself*, section 52; public domain) opened
the old site. It now closes this one, in the same yellow as the top, with "yawp" written as in the logo. At the top it
would have competed with "Go on, say something."

## D60. Speech edits a page, it does not only add to it (amends D36)

Pages is for writing long pieces by voice. Drafting worked, but every recording went to the end of the page, so
changing the third paragraph meant going back to the keyboard. Now, in both apps:

- **Words go where the cursor is**, and spoken over a selection they replace it. At the end of the page, or on an
  empty line, they are a paragraph of their own; elsewhere they join the sentence. A selection's outer spaces and line
  breaks stay, and the model's full stop is dropped when the sentence goes on. Capitals are left as heard, because
  lowering them would spoil names.
- **The place is fixed when recording begins** and moves with the text, so scrolling, tapping or typing meanwhile does
  not misplace the words. Only the very words that were selected are replaced; if they were edited meanwhile, the
  speech goes after them. Rejected: the cursor when recording ends, which on a phone is wherever a finger last landed.
- **Undo** takes back the last passage whole and selects what it had replaced, to be spoken over again. It shares the
  button with Polish's Revert and, like it, goes away when the page is edited, so it never throws away typing. The
  phone's Revert did not go away, and could; fixed.

On the phone, a page left while recording still gets the words at its end. The rules are written twice, in
`linux/src/pages.rs` and `PageEdits.kt`, with the same test cases.

Rejected: formatting toolbars, more spoken commands (hard to remember, and they fire when the words are meant),
writing or continuing text with AI, and goals, templates or tags. The test for a new idea is whether it helps someone
keep talking or fix what they just said.

## D61. Earbuds as the microphone, and a line that says which one hears you (amends D31, D41)

The owner dictated with Sony earbuds in and saw an almost flat line. yawp was recording from the laptop's own
microphone, the system's default, and nothing said so. Three faults, found on that laptop (PipeWire, WirePlumber 0.5):

- **Earbuds were never listed.** While they play music, Bluetooth earbuds have no microphone, only a stand-in without
  the driver yawp asked for. Recording from the stand-in makes WirePlumber switch them to headset mode and back. It is
  now listed. Choosing by name could also have opened the earbuds' speaker, which has the same name, and recorded the
  music; only microphones are looked at now.
- **The line used RMS x 8**, which leaves ordinary speech at a laptop's microphone in the bottom fifth. It now uses the
  phone's scale, -55 to -15 dBFS (D41 waited for a real voice on the desktop). A quiet room measured -57 dBFS there and
  -73 dBFS through the earbuds, so both rest flat.
- **Nothing said which microphone was open.** The desk now names it. The earbuds gave 1.6 s of digital silence before
  their first sound, and words said then are lost, so the pill and desk say "Wait for it" and the chirp waits for the
  first sound. A muted microphone stays there, which is the truth.

The default stays the system's. Rejected: choosing earbuds by itself whenever they are connected. They start late, and
headset mode turns music into telephone sound, so it is for the user to choose.

## D62. A page fills the window, and Home shows it once (amends D36, D60)

The owner found that pages opened in a pop-up, that a new one asked for a folder and offered "Chapter 1" as its title
before anything could be written, and that everything said in a page turned up again on Home. On Linux:

- **One window.** The list and the editor are pages of the main window (`AdwNavigationView`), with Escape to go back.
- **No questions first.** A new page opens at once with an empty title that reads "Untitled". The title is the file's
  name, so naming the page renames the file; a taken name gets a number and never opens or replaces the other page.
  The file is made with the first words, so a page opened by mistake leaves nothing. New pages have no folder, pages
  in folders stay in them, and a folder is shown where there is one: real folders can come later without a change to
  the files. The new page no longer starts with a "# Title" line, which said the name twice.
- **Words live in one place.** What is spoken into a page is not also kept in history. If the page cannot be written,
  or was deleted meanwhile, it goes into history after all. Home lists pages by when they were last written, between
  the dictations. Passages spoken into pages before this stay in history, as nothing marks them.
- **Where words go is settled when recording begins**, page included: leaving the page no longer sends them elsewhere.
  The typing shortcut, pressed in a page's text, counts as speaking into the page, so the words get its spacing and
  Undo instead of being pasted.
- **Faults found in the editor:** typing at the bottom ran out of sight, because the text was not what scrolled; every
  key waited for the disk (now 0.4 s after the last, and at once on leaving); nothing showed that yawp was listening;
  pages could not be renamed or deleted; and a page kept saying "Polishing..." if its file moved meanwhile.
- **Android does the same**, with its own faults mended: nothing kept the text above the keyboard, typing ran out of
  sight, opening the Polish settings closed the page, a file changed by a sync was written over, and a page reopened
  quickly could be read before its last save. All page files are now used on one thread, in order.

Rejected: a second, larger window (still two places to look), and naming a page from its first words, which would keep
renaming the file while a sync tool watches it.

## D63. Folders are optional, and a dictation moved into one becomes a page (amends D36, D62)

The owner asked for real folders, with Home still showing everything. Pages in subfolders were already listed, but yawp
could not make, rename or empty one.

- **A folder is a directory, one level deep.** Nothing else records it, so an Obsidian vault or a sync sees the same.
  Hidden directories are never shown. No nesting, tags or colours: they would ask for decisions before writing.
- **Writing comes first.** A new page has no folder unless it is started while looking at one. It can be moved from the
  list or while open; a taken name gets a number, as in D62.
- **A dictation moved to a folder becomes a page** named after its first six words, and leaves history, because words live
  in one place. The file keeps the time it was said, so it stays where it was on Home (except in a folder chosen through
  Android's picker, which does not let an app set that). Undo brings it back, unless
  the page was written in since. Giving history entries a folder of their own was rejected: "folder" would then mean
  two things, one of them invisible outside yawp.
- **Deleting a folder never deletes writing.** Its pages move out. If it holds anything that is not a page, nothing is
  moved and yawp says what is there. A name that is taken is refused, not merged.

## D64. The journal is always in sight in Pages (amends D36, D63)

The owner liked Today's journal and could not find where its entries went. They were in the `Journal` folder, behind a
button that looked like any other folder and was missing until the first entry existed.

- **"Journal" is always there, first after "All pages"**, and going back from today's entry shows it. Its pages go by
  the day they are for, not by last change, and are called by that day in words. The files keep names like
  `2026-12-24.md`, which sort by themselves and match Obsidian's daily notes.
- **It cannot be renamed or deleted from yawp**, or Today's journal would start a second one beside it.
- **Looking at today and leaving keeps no file.** A name yawp gave is no reason to make one; D62 already said so of
  "Untitled".
- Rejected: a calendar, and a Journal button on Home. Home already shows each entry, and one place to look is enough.

## D65. Parakeet Accurate and Multilingual are fetched file by file, from a fixed commit (amends D5, D23)

On 2026-12-24 the engine's project replaced its release archives of both models in place. The checksums in `assets.tsv`
no longer matched, so every new install of either would have been refused, in the released app too. It had happened to
`parakeet-v3` before, and a new checksum only repairs it until the next time.

- **The files now come from the project's own Hugging Face repositories, at an address that names a commit**, whose
  contents cannot change. Each file has its own row and checksum in `assets.tsv`; the rows with one name make one model.
- **They are the files yawp was measured with**, not the replacements: their published checksums equal those of the
  copies installed on the development laptop.
- A model still arrives whole or not at all: `kind` is written only after its last file is verified.
- The download is larger (661 MB instead of 482 MB for Accurate), because single files are not compressed. Unpacking,
  slow on a phone, is gone.
- A dropped connection no longer starts a download over: both apps go on from the bytes they have. They give up after
  about four minutes in which nothing new arrives, or half a minute if a file never began, and at once when the server
  says no or the disk is full. Only then is what had arrived deleted. curl's own `--retry` was tried first and
  rejected: it began again at the first byte. Against a test server that dropped the line, answered "busy" in between,
  or could not resume, the desktop's download arrived identical each time.
  On a simulated phone, a download cut off by airplane mode went on from the same byte 20 s later.
- Android asks for 2.5 times the size in free space only for archives, which lie beside their unpacked files for a while.
- A test on Android compares its catalogue with `assets.tsv`, so the two apps cannot drift apart.

`parakeet-110m` and the voice detector stay on GitHub: their files there have not changed since they were pinned.
Rejected: a copy of the models in yawp's own releases, which would be ours to keep and to license-check for good.

## D66. A long passage with hardly a letter in it is heard again in two parts

Parakeet Accurate sometimes returns nothing at all, or one word, for many seconds of clear speech. In one test dictation
it dropped a passage of 27.7 s, 45 words, without an error. The same audio cut into fixed lengths (14 minutes) shows
that length brings it on: none of 105 passages of 8 s, none of 60 of 14 s, 1 of 42 of 20 s, 1 of 30 of 28 s. Fast did
not do it at any length.

- **Six seconds or more of audio with less than a letter for every second of sound is not believed.** It is cut
  at the quietest moment in its middle half and each part is heard on its own, again in parts if need be. The parts are
  kept only if they hold more. Both apps do the same. Letters are counted, not words, because Japanese, Chinese and
  Thai have no spaces between them.
- Replayed before and after, through the same phrase cutting as in the app:

| | 24 dictations with pauses, 2,101 words | 40 clips of unbroken speech, 4,156 words |
| --- | --- | --- |
| `parakeet-v2` before | 4.71% wrong | 2.24% wrong |
| `parakeet-v2` after | 2.57% wrong | 2.24% wrong |
| `parakeet-110m` before and after | not run | 2.84% wrong |

- **The whole gain is that one passage.** Every other text is the same to the letter, and so are the waits. This is a
  rare fault made rarer, not a model that hears better.
- On a simulated phone the same recording came out whole with and without this, as its speech is cut at slightly other
  places there. So on the phone it is shown to do no harm, not yet to help.
- Asking again could invent words. White, pink and brown noise, hum, typing and tones gave none, with either model. Ten
  voices at once gave Fast six words where it had given none; Accurate already wrote words for them before.
- Long loud noise costs up to five times the decoding, which happens in the background except for the last phrase.

Rejected: shorter passages for everyone. That would cost accuracy in all speech to cure a fault in little of it.

## D67. The model stays out of swap, and is woken if it could not (amends D4)

"No dictation ever waits for a model to load" was not true after a break. Linux swaps out memory unused for hours, and
the model is most of yawp's. On the development laptop the service had 449 MB in swap, and dictations after a long gap
took 1.0 to 1.8 s where 0.1 to 0.2 s is usual. Forced on purpose (`memory.reclaim` on a group holding only the test, 6 s of
speech, 5 rounds, other work running):

| | Usual | Swapped out | Swapped out, woken first | Swap not allowed |
| --- | --- | --- | --- | --- |
| `parakeet-110m` | 0.13 to 0.22 s | 0.96 to 2.1 s | 0.40 to 0.60 s | 0.12 to 0.16 s |
| `parakeet-v2` | 0.47 to 0.68 s | 4.0 to 10.4 s | 1.0 to 1.5 s | 0.40 to 0.44 s |

- **The login service asks systemd for `MemorySwapMax=0` at every start.** It takes 16 ms, needs no privilege and
  also reaches installs whose service file is older. Writing to the control group directly was tried: systemd undoes it
  at its next reload.
- **A yawp started by hand cannot ask**, as it shares its group with other programs. It decodes a second of silence as
  recording begins if it was unused for 5 minutes, so the model is read back while the user speaks. When nothing was
  swapped this costs 0.03 to 0.14 s of work that nobody waits for.
- The price is that the model always occupies memory: about 0.3 GB for Fast, 1.1 GB for Accurate.

Rejected: `mlock`, which needs unsafe code and a limit most systems set at 8 MB.

## D68. Not adopted: decoding ahead at the first short pause; more threads; a newer engine

- **Decoding ahead.** The last phrase could be decoded at a pause of 0.2 or 0.3 s, in the hope that the speaker had
  finished. Replayed with fixed decoding costs, so other work could not distort it (24 dictations, 14 minutes,
  `parakeet-110m`): stopping 0.1 or 0.3 s after the last word gained nothing (median 307 ms either way), stopping
  after 0.6 s gained 100 to 190 ms, and decoding work about doubled. For `parakeet-v2`, 0.3 s also gained nothing (793 ms either
  way). Only 1 of the 42 dictations in the owner's log ended with a pause long enough to be decoded already. Not worth
  the battery.
- **Threads.** With `parakeet-v2`, 3, 6 and 8 threads were within the noise of 4, and keeping to the performance cores was
  no better. 4 stays.
- **sherpa-onnx 2.0.4** carries the same ONNX Runtime (1.28.2) as 2.0.3 and changes nothing in how Parakeet is decoded
  offline, so no gain in speed is to be expected from it.

## D69. Not adopted: Parakeet Redux as a faster Accurate

Redux, a model by Moondream (CC BY 4.0), was published in the engine's format on 2026-12-24. Measured on
the development laptop, on 130 recordings and 7,651 words, through the app's own phrase cutting:

| | Words wrong | 6 s of speech | 15 s of speech |
| --- | --- | --- | --- |
| `parakeet-v2` (Accurate) | 169 (2.2%) | 0.48 s | 0.99 s |
| Redux | 211 (2.8%) | 0.57 s | 1.15 s |
| `parakeet-110m` (Fast) | 204 (2.7%) | 0.19 s | 0.33 s |

- Its file is as large as Accurate's (652 MB), it was no faster, and it made as many mistakes as Fast.
- Times are the best of 6 runs, taken in turns, with other work on the laptop. Accurate includes the change of D66.
- So Fast does trade accuracy for speed: about a third of Accurate's time, and about a fifth more mistakes. Both stay.

Its sister model Ultra was not compared: the connection was too slow to fetch it.

## D75. What cannot be undone is asked about first, with the number

Choosing a shorter time under "Keep dictations" deleted everything older at once, without a word: one slip in a
drop-down could empty years of history. Deleting an unfinished recording did the same to words nobody had read yet.

- **Yawp says how many dictations would go and waits for a yes.** Nothing is asked when nothing would be deleted, and
  Cancel puts the old choice back. Unfinished recordings are asked about one by one. Both apps do the same.
- **Deleting one dictation still asks nothing**, because Undo is offered right after, which is kinder than a question.
- Rejected: Undo for a shorter time as well. It would need the deleted text to be kept somewhere, when deleting it is
  the purpose of the setting. Also rejected: waiting until the next day to delete, which leaves the user unsure
  whether the setting worked.

## D76. Review of the changes since 1.0.0: what was fixed, and what was left

A second reviewer (Gemini Neon) read them all. Each finding was checked in the code before anything was
changed. Fixed, with the reason where it is not obvious:

- **Android: settings are read before anything can change them,** on the main thread. A change made while they were
  still being read in the background was saved over them, on top of the defaults. They are one small file; history, which
  can be large, is still read in the background.
- **Android: the service that keeps a voice note recording is stopped only once it is in the foreground.** Android closes
  an app that stops it sooner, which a very short note could do. One that is no longer wanted when it gets there ends
  itself.
- **Android: a change from another app is taken into the open page only when the page's file is that change's base.**
  Otherwise both versions are kept (D62).
- **Undo of "move to a folder" puts the dictation back in history before it deletes the page.** A failure in between
  leaves it in both places, not in neither.
- **A folder cannot be called Journal.** It would be taken for the journal, which cannot be renamed or deleted.
- **HTTP 416 to a resumed download means that all of it is here.** The checksum decides whether it is right.

Left as they are:

- **Home's search on Linux reads every page at each key.** Reading 1,000 pages took 9 ms here, so a cache is not worth
  keeping right.
- **The voice note notification from Android 13.** It needs a permission yawp does not ask for. Android's own microphone
  indicator shows either way.
- **A dictation typed by shortcut with a page open reaches history a second later** (D62). It has been typed by then.

## D77. A row is chosen through its action, and this is checked with a real mouse

Pages could not be opened with the mouse on Linux: the rows listened to `GtkListBoxRow::activate`, which GTK sends for
the keyboard alone. Copying a dictation by clicking it had the same fault since the first version. Every test and trial
had used the keyboard, so nothing noticed.

- **Rows get an action (`ui::when_chosen`),** which GTK runs for a click and for the keyboard.
- **`clippy.toml` refuses `ListBoxRow::connect_activate`,** so `scripts/verify` fails if it comes back.
- **A trial of the window before a release uses a pointer too,** not only keys.

Rejected: a click gesture beside the keyboard signal. That is two ways to do one thing, and a click on a button in the
row would count twice.

## D78. The phone decodes with 3 threads, and wakes the model as recording begins (amends D47, D67)

In 63 dictations on the owner's Pixel 9 Pro XL the usual wait was 1.0 s, and 21 waits passed 1.5 s. The same engine
and model, timed on that phone outside the app, showed two causes (`parakeet-v2`, medians of 7 runs, screen locked):

| 10 s of speech | 2 threads | 3 threads | 4 threads | 6 threads |
| --- | --- | --- | --- | --- |
| All cores | 0.76 s | 0.59 s | 0.56 s | 1.14 s |
| Without the fastest core, two rounds | 1.28, 1.38 s | **1.07, 1.05 s** | 1.47, 1.45 s | not run |

- **3 threads, not 4.** This phone keeps its fastest core for the app in front (other visible work gets cores 0-6), and
  yawp mostly types into other apps. That leaves three middle cores, and a fourth thread on a slow core holds them up.
  D47 found no difference, most likely because yawp was in front.
- **The setting has a new name in `settings.json`, `decoder_threads`.** 1.0.0 wrote its default of 4 for everyone, so
  a 4 there says nothing about a choice. Someone who did choose a number has to choose it again.
- **The model is woken as recording begins** if it was unused for a minute, as Linux does after five (D67). Moved out of
  memory on purpose, it needed 0.7 to 1.0 s for 3 s of speech instead of 0.2 to 0.26 s. After a second of silence,
  decoded while the user speaks, it was back to 0.23 to 0.25 s in 3 of 4 rounds. In the owner's timings, recordings of
  up to 8 s waited 1.6 s after a break of 5 minutes or more, and 0.4 s soon after another. Android offers apps no way to
  forbid swapping. Only Parakeet models are woken: others can take seconds over silence, and the words would wait.

Measured on one phone. On others the number of middle cores differs, so the setting stays.

## D79. The Android app is released as a file, signed with one permanent key

1.0.0 had no Android download, because Android only updates an app with one signed by the same key, and there was no key
fit to keep for good. 1.1.0 has one.

- **The key and its password are on the owner's computer, outside the repository, with a copy kept elsewhere.**
  GitHub never has them, so an attacker who gets into the repository cannot sign an update.
- **If the key is lost, nobody can update.** They would have to uninstall yawp, which deletes what is in it.
- **The certificate names yawp, not a person.** It is in every copy of the app.
- **The app does not look for updates.** It would be one more thing it goes online for.

Rejected for now: Google Play, which needs an account and a review of the accessibility service, and F-Droid, which
builds everything from source, the speech engine included.

## D80. A chosen microphone that stays silent gives way to the default one

The Bluetooth sound link of the owner's earbuds broke while they still counted as connected. yawp showed "Wait for it"
for as long as it was left recording, and nothing was recorded.

- **After 5 seconds without any sound, the recording goes on through the system's default microphone**, and a notice
  names both. Earbuds that work were heard within 2 seconds.
- **Only digital silence counts**, exact zeros or nothing at all: a working microphone in a quiet room gives noise.
- **Only before the first sound.** Earbuds may send zeros in a pause, and changing microphones then would lose words.
- **The setting stays**, so the next recording tries the chosen microphone again.
- What was said in those 5 seconds is lost, so the notice asks for it again. Recording from both microphones at once
  would save it, but would open one the user did not choose each time.

## D81. On Android, short text no cursor can be in is taken for a hint

WhatsApp's empty message box reports its grey "Message" as its text, does not mark it as a hint, and names no hint. yawp
puts dictated words after the text it finds, so messages began with "Message". Read on the owner's phone (Android 16):

| | empty box | box with text |
|---|---|---|
| cursor | none (-1) | at the end |
| ways to move through the text | none | all |
| offers to set the cursor | no | yes |

- **All three must say "empty"**, and the text must be one line of at most 40 characters. A wrong guess would replace
  what somebody wrote, which is worse than a stray word.
- Rejected: a list of known hints such as "Message". It differs by app and language, and is also a word people write.

## D82. On Android, the field with the cursor is looked for inside what Android names

In X, dictated replies were only copied. Asked what has the cursor, Android named the page around the reply box, which
is not a field. X is made with Compose, which seems to know the field only after somebody has looked through its page:
once a test tool had done that, Android named the box. yawp's own editor, also Compose, behaved the same when another
copy of yawp dictated into it.

- **When what is named is not a field, yawp looks inside it** for a field that says it has the cursor, and stops after
  1000 parts. If there is none, the words are copied, as before.
- **The words still go only into the field they were dictated for.** The box in X kept its identity while watched.
- **Password fields in such apps are now recognised too**, so the button hides there as it does elsewhere.
- For showing the button this is done only with a keyboard open, because it runs whenever the screen changes.

## D83. Where a join looks wrong, yawp listens across it

A dictation is settled in passages of about 8 seconds (D43). The model often ends one with a full stop, or starts one
with a capital, in the middle of a sentence. In the owner's 96 phone dictations with `parakeet-v2`, none of the 38 under
8 seconds had such a fault, and up to 28 of the 58 longer ones did.

- **A join looks wrong when its two sides contradict each other:** a stop before a small letter, or a capital with no stop
  before it. Then 5 s on each side are decoded together, and the stop and the capital are taken from that. Only if it has
  the same two words side by side, so a word never changes.
- **It is done while the user still speaks,** from 1 s after the join. Once they have stopped it takes 3 s on each side,
  because they are waiting.
- **The last word before a join is not settled until the next passage is,** as AI Polish must not be sent text that can
  still change.

Test speech, 0.4 s pause. "Right" means the same stop and capital as one decode of up to 12 s on each side: a stand-in,
as the recordings have no true punctuation. The waits use fixed decoding costs, so that other work on the laptop does not
count.

| | Joins right | Stop before a small letter | Words wrong | Median wait | 9 in 10 within |
| --- | --- | --- | --- | --- | --- |
| `parakeet-v2` before | 154 of 202 | 13 | 149 of 6,257 | 0.84, 0.67 s | 1.12, 0.91 s |
| **`parakeet-v2` now** | **168 of 202** | **2** | 149 of 6,257 | 0.86, 0.69 s | 1.12, 1.18 s |
| `parakeet-110m` before | 121 of 188 | 13 | 180 of 6,257 | 0.32, 0.27 s | 0.40, 0.34 s |
| **`parakeet-110m` now** | **159 of 188** | **2** | 180 of 6,257 | 0.33, 0.31 s | 0.57, 0.49 s |

(Waits: longer recordings, then talk.) A stop followed by a capital agrees with itself, so it is not noticed: most of the
faults that are left are of that kind.

Rejected:

- **Making common words small after no stop.** Often the capital was right and the stop was missing: with `parakeet-v2`
  it mended 2 capitals and broke 18.
- **Listening across every join.** In a trial with `parakeet-v2` and 5 s on each side everywhere, the end included, 173
  joins were right instead of 171, for about four times the work. (The table's 168 is the finished code, which hears less
  after a join.)
- **5 s on each side at the end as well.** Two more joins right with `parakeet-110m`, for up to 0.1 s more waiting.
- **Not listening at all once the user has stopped.** No extra wait, but 151 right with `parakeet-110m`, and in a short
  dictation the last join is often the only one.

## D84. The review before 1.1.1: what was changed (amends D80 to D83)

A review with fresh eyes read the changes since 1.1.0. It found nothing of high severity. Changed after it:

- **D80:** a fault of the microphone that was left no longer ends the recording that goes on without it. The user is
  also told when the silent microphone is itself the default, or the default cannot be opened. Asking for the default's
  name has a limit of 2 s, as Stop waits behind it.
- **D81:** unmarked hints are looked for only in WhatsApp, the only app where one was seen. A field elsewhere could say
  the same of real words, and these would be replaced.
- **D82:** the search inside a page stops after 0.3 s instead of 1000 parts, and parts are fetched one by one. The
  privacy text now says that yawp may look through the page around a field; it still keeps and sends nothing of it.
- **D83:** a word such as NASA keeps its capitals when it was heard as "nasa" across a join. A full stop that was taken
  away comes back if the next word turns out to be another. If listening across a join fails, the join is left as it was
  and the dictation goes on. The table in D83 was measured before these changes, which can move it slightly.

Left as it is: with the same word several times around a join ("no, no. No it was"), the wrong pair may be compared, and
the join then stays wrong. No word is lost.

## D85. A word holds its mishearings, and yawp offers to remember a corrected name

"Yawp" was heard as "EAP". To mend that, the user had to know of two lists: the vocabulary, which helps the model listen
(D44), and the exact replacements, which put right what it still got wrong. Muesli (MIT) asks after a correction whether
to remember it; the idea and its threshold for likeness come from there, the code does not.

- **One entry holds a word and what it is heard as.** The settings file keeps its two lists: a mishearing is a
  replacement that writes exactly a word of the vocabulary. So older entries join by themselves, nothing is converted,
  and an older yawp can still read the file. Removing the word removes its mishearings.
- **Only pages are watched, and only the words last spoken there.** yawp sees every edit in its own pages. Elsewhere it
  would have to read other apps' text. The look comes 1.5 s after the typing stops, or when the page is left.
- **It asks, once for each correction until yawp is restarted.** A rule made by itself would silently change every later
  dictation.
- **Only a name is offered:** one word with a capital or a digit, in place of one or two that are spelled alike
  (Jaro-Winkler, 0.64 or more; "EAP" and "Yawp" have 0.72). About 170 very common words are never offered on either
  side. A reworded sentence, "affect" for "effect", or a new capital at the start gives nothing.

Costs: a name in lowercase, or in a script without capitals, is not offered and has to be added by hand. The first word
in the vocabulary makes decoding slower (D44).

Rejected: a new list in the settings file, which an older yawp would drop; and replacing by likeness alone, without a
rule, as "yawn" is closer to "Yawp" (0.88) than "EAP" is.

## D86. Names are also matched by how they sound, more strictly than in Hex

A name in the vocabulary still came out as "Zeroda" or "Buvan" when the model did not follow it (D44), and nobody lists
every such spelling. `core/src/sound.rs` is adapted from Hex (MIT, `licenses/hex.txt`), which compares words by a rough
key of their English sound. It runs after the exact replacements, which are the user's own words.

- **Only what the model shows it guessed at:** a word it capitalized in the middle of a sentence, which sounds the same
  as a listed name and is at most two letters away. Two names that fit equally well change nothing. Addresses, paths and
  common words are left alone.
- **Two or three words become a listed compound** ("open code", "OpenCode") only when they spell it exactly.
- **Only with the models that write nothing but English.** German, for one, gives every noun a capital.

Measured with 58 names and terms on 1.2 million words of ordinary English (the Bible and Debian's `fortunes`), with
Hex's code and with this:

| | Hex at 9490dfa | Here |
| --- | --- | --- |
| Changed passages, of 16,811 | 307 | 258 |
| Ordinary words among them | "Any" to "Anna", "way and" to "wayland", "you to be" to "YouTube" | "Seen" to "Sean", "Grow" to "Groww", after a dash or a quotation mark |

Nearly all of the 258 are other people's names: with "Jon" in the vocabulary, "John" becomes "Jon". That is the price
of the rule, and the reason to list only names you use. The phone's copy gave the same text as this one for all
1,721 lines that changed in a test with 1,500 names.

Not mended by it: "EAP" for "Yawp" (that needs a mishearing, D85), a name in lowercase or at the start of a sentence.
How much it helps in real dictations is not measured; the examples were typed.

Rejected: Hex's rules for the start of a sentence and for compounds that only sound right, for the changes above.

## D87. An unfinished model download is kept, and downloads wait in line (amends D23)

A download went on after a dropped connection, but stopping it, closing yawp or a phone that ended the app threw all of
it away: up to 671 MB on a slow line. And while one model came, no other could be asked for.

- **What has arrived is kept in `models/.partial.NAME/`, each file under its checksum.** So a file that is replaced in
  `assets.tsv` is never continued with half of the old one; such leftovers are deleted at the next install. Every file
  is still checked as a whole before it is used, and one that fails is deleted. A model still arrives whole or not at
  all.
- **A new model is forced to the disk before it is moved into place, and an empty `kind` no longer counts as
  installed.** After a restart about a minute after an install, an Android emulator had `kind` without its text, and
  yawp could not open the model. The list now offers such a model for download again.
- **Resume and delete are the user's to press.** yawp does not go on by itself at the next start, as it may be on a paid
  connection by then. Unfinished downloads are not deleted by age; the list shows them with their size.
- **Downloads wait in line** instead of running together, which would make each slower and the first one later.
- **The time left** comes from the speed of the last half to whole minute, and is only shown after 3 s.
- **A model that arrives while another is in use is offered, not switched to.** The first model still starts by itself.
- **The list gives the share of words wrong from D58.** Multilingual has no such figure yet, so it shows none.

Looked at: Muesli's model screen, which has several times as many models, sorted by use and language, with labels such
as "Recommended" and "Experimental". With three models that would be more to read than to choose from.

## D88. The floating button asks first, and yawp is not called an accessibility tool (amends D79, D82)

Google Play accepts the accessibility service only with a consent screen inside the app, and lets only apps made mainly
for people with disabilities call themselves accessibility tools. yawp helps some of them, but it is made for everyone.

- **`isAccessibilityTool` is gone.** The claim was not true by Google's definition. The cost: apps that hide sensitive
  fields from ordinary accessibility services now hide them from yawp, and there the keyboard is the way to dictate.
  Press reports say Advanced Protection in Android 17 switches off every service that is not such a tool; we have not
  seen that ourselves. The keyboard is the way out there too.
- **A field that yawp cannot see is treated as a password field.** It may be one, hidden from yawp. The words are copied,
  and neither kept in history nor sent to Auto-clean. The cost: in an app whose fields yawp cannot find, they are lost if
  they are not pasted.
- **One consent screen, every time the button is turned on**, also when Android's own switch is already on. It says what
  is read, what is done with it and what is kept, and has "Agree" and "No thanks".
- **Without that agreement the service looks at nothing.** It used to read which field had the cursor as soon as Android's
  switch was on, even with the floating button off in yawp.
- **People who had the button on are asked again.** What 1.1.1 told them said less, and nothing at all if Android's switch
  was on already. So the agreement has a setting of its own, `floating_button_agreed`, and the old `floating_capsule` only
  makes Home ask. Rejected: taking the old setting for a yes.
- **Home offers the button beside the keyboard.** Google wants the screen met in ordinary use, not only in settings.
- **About links to the privacy policy**, which Google also asks for inside the app.

The website and Google Play get the same app, so there is one thing to test and explain. Rejected: a build for Google
Play without the floating button. That is the way out if Google refuses the service, as the keyboard does not need it.

## D89. Joins that end with a full stop and start with a capital are heard across too (amends D83)

D83 left a full stop followed by a capital alone because its two sides agree, and on read-aloud LibriSpeech a 0.4 s
pause usually fell at a real sentence end. In spontaneous phone dictations the opposite happened: decoded on its own, a
passage that settled on a mid-sentence pause ended with a full stop and the next began with a capital. In 40 phone
dictations of 8 s or more (`parakeet-v2`, 0.4 s pause, before D83), 16 had confirmed mid-sentence full-stop-and-capital
breaks, against 0 in 66 shorter dictations. In whole-clip decodes of 5 test recordings with 0.5, 1.0 and 1.5 s pauses
inserted mid-sentence, `parakeet-v2` inserted no false full stop at any length.

- **A join is now heard across unless both sides say the sentence goes on** (no stop and a small letter, or `I` / `I'`
  with no stop; scripts without capitals stay untouched). Genuine sentence endings are confirmed and kept; invented
  stops are removed or become commas, and the next word becomes small.
- **Listening across waits for 3 s after the join instead of 1 s** (`ENOUGH_AFTER_SEAM`), so a 1-second fragment is no
  longer decoded once and cached before the clause develops. Once the user stops, `finish` still mends a shorter tail
  with 3 s on each side.

50 utterances of `librispeech-test-clean-every-10` (451.8 s, 1,274 words, 4 threads, laptop on balanced profile, load
4.3 to 5.3):

| | Words wrong | Wait after speech (p50 / p95 / max) | Speed |
| --- | --- | --- | --- |
| `parakeet-v2`, 0.8 s pause, before | 29 (2.28%) | 594 / 1375 / 1410 ms | 10.6x |
| **`parakeet-v2`, 0.8 s pause, now** | **29 (2.28%)** | **525 / 1216 / 1458 ms** | **11.2x** |
| `parakeet-v2`, 0.4 s pause, now | 30 (2.35%) | 450 / 1131 / 1337 ms | 9.7x |
| `parakeet-110m`, 0.8 s pause, now | 29 (2.28%) | 157 / 415 / 453 ms | 30.5x |
| `parakeet-110m`, 0.4 s pause, now | 30 (2.35%) | 144 / 420 / 454 ms | 28.3x |

Both the Rust core and the Android app apply the same rules. The extra across-seam decodes happen while the user speaks
except when the final passage after the last join is shorter than 3 s.

## D90. Nemotron 3.5 Streaming as a cache-aware streaming model (amends D14, D16)

D14 rejected `parakeet-unified-en-0.6b` streaming on CPU because its buffered streaming re-encodes 5.6 s of left context
on every 560 ms chunk (28 s compute for 7.4 s speech). NVIDIA's cache-aware streaming models reuse encoder state across
chunks instead.

Measured on 50 utterances of `librispeech-test-clean-every-10` (451.8 s, 1,274 words, 4 threads, Core Ultra 7 155H,
balanced profile) and on the owner's Pixel 9 Pro XL (61.0 s, 6 clips, through the exact `sherpa-onnx 2.0.3` JNI library):

| Model (INT8, 560 ms for streaming) | Laptop WER | Laptop speed | Laptop Stop wait (p50 / p95) | Laptop peak RAM | Pixel 9 Pro XL bg cores 0–6 (3T) |
| --- | --- | --- | --- | --- | --- |
| `parakeet-v2` (offline live, 0.8 s) | 2.28% | 10.6x | 594 / 1375 ms | 1.54 GB | ~860–1050 ms (D47, D78) |
| `parakeet-unified-en-0.6b` (offline live) | 2.75% | 11.6x | 526 / 1207 ms | 1.24 GB | not run |
| `nemotron-speech-streaming-en-0.6b` (greedy) | 2.75% | 3.2x | 167 / 297 ms | 0.97 GB | **4.11x RT, 123 ms avg** (beam 4: 2.30x, 221 ms) |
| **`nemotron-3.5-asr-streaming-0.6b` (`auto`)** | **2.75%** | **3.8x** | **140 / 261 ms** | **1.00 GB** | **3.05x RT, 169 ms avg** (all cores: 4.67x, 115 ms) |

- **Added as `nemotron-3.5` ("Nemotron Streaming"), pinned file by file to commit `ab43d895...` (D65), OpenMDW-1.1.**
  Covers 40 language-locales (32 out of the box, including Hindi, Arabic, Japanese, Korean, Mandarin, and European
  languages) with `language = "auto"` (or a `language` file in a custom model dir).
- **Both apps now support `OnlineRecognizer` (`kind = "nemotron"`, also `"nemo_streaming"` / `"online_nemo_transducer"`).**
  Audio streams directly into one `OnlineStream` with endpointing disabled and flushes 0.6 s of trailing silence on Stop:
  zero 8 s chunk cuts or seams by design, live preview as words arrive, and `modified_beam_search` hotwords when a
  personal vocabulary is set.
- **Kept `parakeet-110m`, `parakeet-v2`, and `parakeet-v3` alongside it.** `parakeet-v2` remains more accurate on
  English with richer commas and sentence-final punctuation (Nemotron streaming omits the final period/question mark at
  the end of a recording).
- **Rejected `parakeet-unified-en-0.6b`:** buffered streaming is still too slow on CPU (D14), and its non-streaming
  offline export was no faster and slightly less accurate than `parakeet-v2`. Also skipped `nemotron-labs-unified-asr-0.6b`
  (no `sherpa-onnx` release yet; PR `#4141` is buffered streaming only) and `NVIDIA-Nemotron-3.5-Transcribe-30B-A4B`
  (34B parameters).

## D91. Nemotron Streaming defaults to the system locale and offers a Language picker (amends D90)

D90 defaulted `nemotron-3.5` to `language = "auto"` (`auto_prompt_id = 101`). Its encoder `prompt_dictionary` includes
`en`/`en-US` (`0`), `en-GB` (`1`), and Indian locales such as `hi-IN` (`6`), but no `en-IN`. In real dictations on the
owner's phone and in a 53.9 s laptop test clip of natural Indian-accented English, `auto` frequently misclassified the
opening as `hi-IN` and phonetically transliterated English speech into Devanagari (and dropped words when switching back).
On the exact same 53.9 s clip, `nemotron-3.5` with `language = "en"` (and `"en-GB"`, identical output) stayed 100%
English with zero script flips, and outperformed the English-only `nemotron-speech-streaming-en-0.6b` on both wording
and punctuation.

- **Default from system/device locale:** when `settings.language` is unset (`None`/`null`), both Linux (`LC_ALL` /
  `LC_MESSAGES` / `LANG`) and Android (`Locale.getDefault()`) map the locale to one of 49 verified keys in
  `nemotron-3.5`'s `prompt_dictionary`, falling back to `"auto"` only for unsupported locales. English devices (including
  `en-IN`) start on `"en"` without any manual setup; Hindi, Japanese, European and other devices start on their own
  language.
- **Language picker only when `nemotron-3.5` is selected:** shown in Preferences › Models (desktop) and Speech models
  (Android, plus summarized on the Settings › Speech model row). Changing language updates the active `OnlineRecognizer`
  stream option in place with zero model reload.
- **English name matching (D86) follows the chosen language:** enabled when `nemotron-3.5` is set to English and
  disabled for other languages or `"auto"`.
- **Rejected adding `nemotron-speech-streaming-en-0.6b` as a 5th curated model:** keeps the 4-model catalog uncluttered
  (D87) once `nemotron-3.5` is locked cleanly to the user's language.

## D92. Streaming hardening, spool recovery, and multilingual parity (amends D35, D86, D88, D90, D91)

An audit of D88–D91 turned up edge cases across spool failure, streaming speech detection, language switching, and
multilingual word matching that both apps now handle consistently:

- **Spools are preserved rather than deleted on write failure (amends D35, D90):** if a streaming spool write fails
  mid-recording (such as disk full), the `.pcm` file is closed without deleting instead of discarded, RAM trimming only
  drops samples already flushed to disk (`flushedSamples`), and any unflushed RAM tail is saved alongside the spool on
  failure (while clean finishes and cancellations still remove the closed spool). If finalizing a spool throws while
  the `.pcm` stays recoverable on disk, the user is told it returns on restart instead of saving a tiny RAM tail as if
  the whole recording were kept.
- **Streaming speech detection ignores single-frame clicks (amends D90):** both apps use a 100 ms sliding window of ten
  10 ms sub-windows (`AudibleWindow`), latching speech only when overall RMS is at least -46 dBFS and at least 6 of 10
  sub-windows meet that floor, so a 32 ms click cannot turn silent audio into `"No words were recognised"`.
- **D86 English name matching snapshots the session's active language (amends D86, D91):** changing language mid-session
  or inside the reload debounce no longer tidies an active dictation with the new language while the stream decoded in
  the old one.
- **Locale mapping checks `Hans` before region and rejects NUL bytes (amends D91):** `zh-Hans-HK`/`TW`/`MO` map to
  `"zh-CN"` before region fallbacks; both Linux and Android reject `'\0'` in `language` settings (and Rust filters it
  in `Engine::set_language` and custom model `language` files) so `sherpa-onnx` cannot abort on `CString::new`.
- **Android word-edge trimming matches Rust for Indic and Thai combining marks:** `TextProcessor.isEdgeCodePoint` uses
  `Character.isAlphabetic(cp)` alongside `isLetterOrDigit` and Indic marks so Devanagari vowel signs, anusvara,
  candrabindu, visarga, and Thai combining vowels are no longer stripped as punctuation while danda (`।`, `॥`) stays an
  edge.
- **Floating mic tap walks the accessibility tree at most once and treats non-editable fallback pages as private
  (amends D88):** `handleCapsulePressDown` reuses `refreshWindowContext`'s resolved node, and non-editable container
  nodes fall back to private/copied-only mode.

## D93. Universal Linux distribution & desktop support with zero new Rust crates (amends D25, D27, D30)

Three build choices previously restricted the Linux release archive to Debian 13 / Arch / 2025+ wlroots desktops:
`pango v1_56` (used solely to register the bundled font), compiling against Debian 13's `glibc 2.41`, and linking
`libgtk4-layer-shell.so.0` without a fallback for distributions (Ubuntu 24.04 LTS, Linux Mint 22) that do not package
it. Meanwhile `sherpa-onnx` v2.0.3 static libraries require only `GLIBCXX_3.4.29`, and yawp already targets GTK 4.14
and libadwaita 1.5 (the exact Ubuntu 24.04 LTS versions).

- **Drop `pango v1_56` (amends D27):** `AlbertSans.ttf` is now installed into `$XDG_DATA_HOME/fonts/yawp/` by
  `scripts/install` and ensured before GTK initializes in `ui::ensure_bundled_font()`. Fontconfig discovers it on every
  Pango version (including Ubuntu 24.04's Pango 1.52) with one fewer crate and no `unsafe` FFI.
- **Build portable releases on Ubuntu 24.04 (`glibc 2.39`) with an ELF ABI gate (amends D25):** `linux-download.yml`
  builds on `ubuntu-24.04`, pins `gtk4-layer-shell` v1.3.0 by commit + SHA-256 in `assets.tsv`, sets
  `RUNPATH=$ORIGIN/../lib/yawp`, and runs `scripts/check-abi` to fail CI if `GLIBC > 2.39`, `GLIBCXX > 3.4.32`, or
  `pango_font_map_add_font_file` ever re-enters the binary. `scripts/install` uses the host system's
  `libgtk4-layer-shell.so.0` when present (so rolling distros keep it matched to their GTK 4) and installs the bundled
  fallback copy only when absent.
- **Clean multi-backend pasting without new crates (amends D30):**
  - *wlroots / virtual-keyboard Wayland* (Hyprland, Sway, Niri, River, COSMIC): unchanged (`wl-clipboard` + `wtype`).
  - *X11* (Linux Mint Cinnamon, Xfce, MATE, i3, Ubuntu X11): `xclip` (saving/restoring both `clipboard` and `primary`
    with `UTF8_STRING` support and `x-kde-passwordManagerHint` exclusion) + `xdotool key --clearmodifiers Shift+Insert`.
  - *GNOME & KDE Plasma 6 Wayland*: `org.freedesktop.portal.RemoteDesktop` (`NotifyKeyboardKeysym` for `Shift+Insert`,
    `persist_mode = 2`, rolling single-use `restore_token` persisted atomically at `0600` in
    `$XDG_STATE_HOME/yawp/portal-token`) + `org.freedesktop.portal.Clipboard` (avoids `wl-copy`'s focus-stealing
    workaround on GNOME Mutter, which omits `wlr-data-control`), all implemented directly over `gtk::gio::DBusConnection`
    with zero new crates and zero `unsafe`.
- **Both hold-to-talk and press-to-toggle everywhere:** `portal::GlobalShortcuts` integrates
  `org.freedesktop.portal.GlobalShortcuts` silently on startup (no unasked dialog) and exposes a native *Choose…* button
  in Preferences › Shortcut for *Hold to talk* (`Activated` → `Start`, `Deactivated` → `Stop`) and *Press to start,
  press to stop* (`Activated` → `Toggle`) on GNOME 48+ (Ubuntu 26.04+), KDE Plasma 6, and Hyprland. Preferences ›
  Shortcut also adapts to `$XDG_CURRENT_DESKTOP` and resolves the full `yawp-ctl` path when `~/.local/bin` is not in
  `PATH`.
- **Autostart across systemd and XDG desktops:** `login::set` uses `yawp.service` (keeping D67's `MemorySwapMax=0`)
  when `graphical-session.target` is active, and `~/.config/autostart/io.github.bebhuvan.Yawp.desktop` on desktops that
  do not activate `graphical-session.target` (Linux Mint Cinnamon, Xfce, MATE, plain X11).
- **Rejected:** `ydotool` / `/dev/uinput` (root daemon / `input` group security trade-off, D30), GNOME Shell extensions
  (break across releases), IBus engine (conflicts with user keyboard layouts / IMEs), Flatpak as primary package
  (adds `yawp-ctl` latency and fights systemd/clipboard/local-CLI Polish pipes), and heavy D-Bus/async Rust crates
  (`zbus`, `tokio`, `ashpd`) when `gio::DBusConnection` is already linked.


