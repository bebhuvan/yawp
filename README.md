# yawp

Fast, private voice typing. Hold a key, speak, let go: your words are typed into whatever window
has focus. Speech recognition runs entirely on your own computer: no account, no cloud, no
network except to download a model you choose.

A small native app keeps your dictations to search, star, copy and export, downloads and switches
models, and shows a recording pill while you speak. History stays on your computer, readable only
by you, for as long as you choose (a month by default; starred dictations are always kept).

Linux (Wayland) and Android (`android/`), sharing one Rust speech-to-text core (`core/`).

## Why it is fast

- **The model stays loaded.** yawp runs in the background and holds it in memory; pressing the
  key costs milliseconds, not the seconds a model takes to load.
- **It transcribes while you speak.** A voice-activity detector finds each pause, and the phrase
  before it is decoded while you are already saying the next one. When you let go, only the last
  phrase is left, so the wait stays short however long you talk.
- **Nothing in the way.** One native binary (GTK 4 and libadwaita, no browser engine, no
  Python), no resampling (the sound server delivers 16 kHz audio directly), and text pasted in one
  keystroke (`Shift+Insert`, clipboard and primary selection saved and restored in the background),
  so long dictations arrive instantaneously across terminals, browsers, and editors.
- **Measured, not claimed.** `scripts/bench` reproduces every number below on your own machine.

## Benchmarks

Provisional: every tenth utterance of LibriSpeech test-clean (262 utterances, 32 minutes),
on an Intel Core Ultra 7 155H laptop (mains power, balanced profile) **with other heavy work
running**. "Wait" is the
time from the end of speech to finished text. Numbers for a quiet machine are coming.

| Model | Word error rate | Wait, median | Wait, 95th percentile | Memory |
| --- | --- | --- | --- | --- |
| `parakeet-110m` (default) | 2.77 % | 143 ms | 428 ms | 0.5 GB |
| `parakeet-v2` (most accurate) | 2.30 % | 481 ms | 1823 ms | 1.5 GB |

How these were chosen, and what was measured and rejected, is in
[DECISIONS.md](DECISIONS.md) (D14 to D16). Reproduce them with [`scripts/bench`](#benchmark).

## Install (Linux)

Needs a Wayland desktop, PipeWire, `wtype`, `wl-clipboard` and Pango 1.56 or newer (Debian 13, Arch). To build:
Rust, `clang`, and the PipeWire, GTK 4, libadwaita and gtk4-layer-shell development files.

```bash
# Arch
sudo pacman -S --needed rust clang pipewire wtype wl-clipboard gtk4 libadwaita gtk4-layer-shell
# Debian 13 / Ubuntu 25.10+
sudo apt install rustup clang libclang-dev pkg-config libpipewire-0.3-dev libasound2-dev \
  libgtk-4-dev libadwaita-1-dev libgtk4-layer-shell-dev wtype wl-clipboard
```

```bash
git clone https://github.com/bebhuvan/yawp && cd yawp
scripts/fetch sherpa-onnx-lib          # the speech engine, checked against its SHA-256
cargo build --release
install -Dm755 target/release/yawp ~/.local/bin/yawp
install -Dm644 dist/io.github.bebhuvan.Yawp.desktop ~/.local/share/applications/io.github.bebhuvan.Yawp.desktop
install -Dm644 dist/io.github.bebhuvan.Yawp.svg ~/.local/share/icons/hicolor/scalable/apps/io.github.bebhuvan.Yawp.svg
```

Open **yawp** from your app launcher (or run `yawp`). On first run it offers to download a speech
model; every download is checked against the SHA-256 recorded in `assets.tsv` and refused if it
differs. Then, in Preferences:

- **General › Start at login** keeps yawp ready in the background from the moment you log in
  (a systemd user service; `journalctl --user -u yawp` shows timings, never your words).
- **Shortcut** lists the commands to bind, with copy buttons.

The background service needs the session's `WAYLAND_DISPLAY`; desktops started through `uwsm`
(Omarchy, recent Hyprland setups) provide it. Otherwise run
`systemctl --user import-environment WAYLAND_DISPLAY` once per login.

### Bind a key

Hold-to-talk on Hyprland (`hyprland.conf` syntax):

```ini
bind  = , F9, exec, yawp start
bindr = , F9, exec, yawp stop
```

Or one key that toggles: `bind = , F9, exec, yawp toggle`. `yawp cancel` throws a recording away.
Toggling suits hands-free dictation: tap, walk away (Bluetooth earbuds work as the microphone),
tap again. A recording stops itself after 10 minutes. The text is typed into whatever window is
in front when it stops; it is always in history too.
Prefer a key without modifiers: text typed while a modifier is still held could trigger shortcuts.

## Use

| Command | What it does |
| --- | --- |
| `yawp` | Open the window, starting yawp if it is not running |
| `yawp daemon` | Run in the background, waiting for the shortcut (what the login service runs) |
| `yawp start` / `stop` / `toggle` / `cancel` | Control the running yawp |
| `yawp note` | Start a note, or stop and save it: kept (starred) in history (and appended to any open Page), never typed |
| `yawp paste-last` | Paste the last completed dictation again into the focused window |
| `yawp fetch [NAME...]` | List models (including custom ones), or download and verify them |
| `yawp transcribe FILE.wav...` | Print the text of 16 kHz WAV files |
| `yawp bench [--live [--pause S] [--join S]] [--vocabulary FILE] DIR` | Accuracy and speed over `DIR/*.wav` with `.txt` references |

In the window, the record button (top right) records a **note**: nothing is typed, the text goes
straight into history, starred so the history setting never removes it. Type to search (every word
must match), click a dictation to copy it, star the ones to keep, and export what is shown as
Markdown, plain text, JSON or CSV from the menu.

Text reaches the focused window by pasting: yawp puts it on the clipboard, presses Shift+Insert,
and puts back what you had copied a quarter-second later.

Preferences:

- **General**: the recording pill; the pause that ends a phrase; the **microphone** (one that is
  not connected, such as switched-off earbuds, falls back to the system default); soft **sounds**
  when recording starts and stops; **spoken commands** (`new paragraph`, `new line`, `scratch that`)
  and optional **filler-word removal** (`um`, `uh`, `er`, `hmm`); how long history is kept;
  **appearance** (light, dark or the desktop's); start at login; decoder threads.
- **Unfinished recordings** (under General, when there are any): live recordings spool to disk
  every ~2 s (`0600`) and are deleted on clean finish or cancel. If the microphone drops out,
  decoding fails, or yawp is killed mid-recording, the audio is recovered here so you can try it
  again with whichever model is chosen now; audio is never kept for a dictation that worked.
- **Pages & Polish**: long-form writing (journal, blog posts, book chapters) stored as plain `.md`
  files in `~/Documents/yawp` (or pointed directly at an Obsidian vault or Syncthing folder).
  Recording a note while a Page is open appends directly as a new paragraph. Optional on-demand
  **AI Polish** runs only when clicked (on selected text or the whole page, with 1-click Revert)
  via either an OpenAI-compatible HTTP endpoint (BYOK: OpenRouter, Gemini, OpenAI, Ollama) or a
  local CLI pipe (`stdin` → `stdout`).
- **Words**: your vocabulary, the names and terms Parakeet listens for and Auto-clean spells right
  (Latin letters only: Parakeet cannot write other scripts); and replacements, what to write
  instead of something the model gets wrong, such as
  `bhuvan` → `Bhuvanesh`. Matched as whole words in any case (preserving Indic virama/nukta marks);
  leave the right side empty to drop a word, such as `um`.

| File | Holds |
| --- | --- |
| `~/.config/yawp/settings.json` | Your choices: model, history length, pause, threads, pill, Pages & Polish |
| `~/.local/share/yawp/history.jsonl` | Dictations, one per line, readable only by you |
| `~/.local/share/yawp/models/` | Downloaded and custom models |
| `~/.local/share/yawp/unfinished/` | Audio of failed or interrupted dictations, until tried again or deleted |
| `~/Documents/yawp/` | Plain-Markdown long-form Pages (configurable, Obsidian/Syncthing-ready) |

Models: `parakeet-110m` (Parakeet Fast, the default), `parakeet-v2` (Parakeet Accurate, English),
`parakeet-v3` (Parakeet Multilingual, 25 European languages). You can also place any compatible
`sherpa-onnx` model directory (with a `kind` file naming `parakeet`, `nemo_ctc`, `canary`,
`cohere_transcribe`, `whisper`, `moonshine`, `sense_voice`, or `qwen3_asr`) under
`~/.local/share/yawp/models/<name>/` and select it in Preferences › Models.

## Benchmark

```bash
LIVE=1 EVERY=10 scripts/bench librispeech-test-clean parakeet-110m parakeet-v2   # the table above
scripts/bench librispeech-test-clean parakeet-110m       # whole test set, whole-utterance decoding
```

Downloads and verifies whatever is missing, converts the test set once, and prints word error
rate, the wait after speech ends (median and 95th percentile), speed and peak memory per model,
with the machine, power state and load. `LIVE=1` decodes phrase by phrase as the app does,
`EVERY=N` uses every Nth utterance, `THREADS=N` sets decoder threads.

Audiobook readers say nothing about your accent or your names, so measure those on your own voice:

```bash
scripts/voice-test record            # read the 40 sentences in voice-test/ aloud, about 10 minutes
scripts/voice-test run parakeet-v2   # word error rate, without and with voice-test/vocabulary.txt
```

The recordings stay in `~/.local/share/yawp/bench/my-voice`, readable only by you.

## Develop

`scripts/verify` is the one quality gate (format, lints as errors, tests, dependency audit, shell
checks); CI runs it on every push. Tools are pinned in `mise.toml` (`mise install`). Enable the
secret-scanning pre-commit hook once per clone: `git config core.hooksPath .githooks`.

```text
core/          what every platform shares: multi-family engine, live phrase decoding,
               history search and export, spoken commands/text, scoring
linux/         the Linux app: background service, microphone, control socket, pasting,
               models, settings, history, Pages, AI Polish transforms, benchmark
linux/src/ui/  the Desk window, Pages editor, preferences, recording pill, stylesheets
android/       the Android IME & companion app (Kotlin + Jetpack Compose)
scripts/       fetch (build inputs and datasets), bench, voice-test, verify
voice-test/    sentences and vocabulary for measuring accuracy on your own voice
dist/          systemd unit, launcher entry, icon
```

Before changing anything, read [DECISIONS.md](DECISIONS.md) (why it is built this way) and
[LEARNINGS.md](LEARNINGS.md) (what surprised us).

## Licence

MIT. Models carry their own licences (Parakeet: CC BY 4.0, by NVIDIA; Silero VAD: MIT);
LibriSpeech is CC BY 4.0. The bundled Newsreader typeface, by Production Type, is under the SIL Open
Font License 1.1 (`linux/src/ui/fonts/OFL.txt`).
