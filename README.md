# yawp

**Voice typing that keeps your voice on your own device.** Hold a key, speak, let go: your words are
typed into whatever window has focus. For Linux and Android, free and open source, no account.

- **Accurate and quick.** It runs NVIDIA's Parakeet on your own processor, no graphics card needed, and
  does most of the work while you are still speaking.
- **It learns your words.** List the names and terms you use and the model listens for them.
- **Nothing gets lost.** Everything you say is kept in a history you can search and export. A recording
  that fails, or is cut short by a crash, is kept to try again.
- **Yours to clean up.** Spoken commands ("new paragraph", "scratch that"), filler-word removal and
  replacements work offline. Tidying by an AI model of your choice is there if you want it.

![The yawp window while it listens: a line that loops as you speak, and the history below](docs/app-light.webp)

## Privacy, exactly

Speech recognition is always local, and **audio never leaves your device**. yawp has no account, no
analytics and no server of its own. It uses the network for two things only:

1. **Downloading a speech model** when you ask for one.
2. **AI clean-up, if you use it.** Two optional features send *text* to a provider you choose and pay, or
   to a model on your own computer: **Polish**, when you press it, and **Auto-clean**, which is off until
   you switch it on and then sends every dictation with your vocabulary list. Auto-clean starts while you
   are still speaking, so a dictation you cancel may already have been sent.

History stays on your device for as long as you choose (a month by default; starred items stay). More in
[SECURITY.md](SECURITY.md).

## How fast, how accurate

Measured on recordings from LibriSpeech, a public set of people reading audiobooks. "Wait" runs from the
end of speech to finished text, before any AI clean-up.

| Laptop, Intel Core Ultra 7 155H | Words wrong | Usual wait (median) | 95 in 100 within | Memory |
| --- | --- | --- | --- | --- |
| Parakeet Fast (the default) | 148 of 5,481 (2.7 %) | 0.14 s | 0.34 s | 0.5 GB |
| Parakeet Accurate | 124 of 5,481 (2.3 %) | 0.46 s | 1.0 s | 1.6 GB |

That is every tenth recording of the set, 262 in all, about 8 seconds each; the command is
[below](#measure-it-yourself). Longer dictation waits a little longer: Parakeet Accurate took 0.7 s (95 in 100
within 1.6 s) on longer passages, with 15 of 1,212 words wrong. On a Pixel 9 Pro XL it took 0.9 s (90 in 100 within
2.7 s), with 13 of 1,217 wrong. Those two were timed before D48, which shortens the longest waits.

Audiobook readers are easier than real life. Your accent, microphone and names will change these
numbers, so [measure your own voice](#measure-it-yourself). How each choice was made is in [DECISIONS.md](DECISIONS.md) (D14 to D16, D43 to D48).

## Install on Linux

**Which distributions and desktops.** One x86-64 release archive runs on **Ubuntu 24.04 LTS & 26.04 LTS,
Linux Mint 22, Pop!_OS 24.04, Debian 13, Fedora 40+, Arch, and openSUSE** (anything with `glibc 2.39+`,
GTK 4.14+, libadwaita 1.5+, and PipeWire):

- **Hyprland, Sway, Niri, River, COSMIC (Wayland with virtual keyboard):** pastes with `wl-clipboard` +
  `wtype` and shows the floating recording pill.
- **Ubuntu / GNOME Wayland and KDE Plasma 6 Wayland:** pastes through the desktop's built-in XDG
  `RemoteDesktop` (+ `Clipboard`) portal after a one-time permission prompt (no root daemon or
  extensions). KDE shows the floating pill and sets both clipboard and primary selection; GNOME skips the
  pill and uses `org.freedesktop.portal.Clipboard` (sets `CLIPBOARD` without stealing focus — works in
  browsers, editors, GNOME Terminal and Ptyxis; terminals that strictly bind `Shift+Insert` to `PRIMARY`
  on GNOME, such as Alacritty, Kitty or Foot, paste with `Ctrl+Shift+V`).
- **X11 (Linux Mint Cinnamon, Xfce, MATE, i3, Ubuntu X11):** pastes with `xclip` + `xdotool`.
- Anywhere automatic pasting is declined or unavailable, yawp still saves to history and leaves the text
  on the clipboard for `Ctrl+V`.

### From a release

Install what it runs on, then download `yawp-…-linux-x86_64.tar.gz` from
[Releases](https://github.com/bebhuvan/yawp/releases):

```bash
# Ubuntu 24.04 LTS / Linux Mint 22 / Pop!_OS 24.04 (GNOME Wayland: add xclip xdotool for X11, or wtype wl-clipboard for Sway/Hyprland)
sudo apt install pipewire libgtk-4-1 libadwaita-1-0 librsvg2-common adwaita-icon-theme fontconfig curl bzip2 wl-clipboard xclip xdotool

# Ubuntu 26.04 LTS / Debian 13
sudo apt install pipewire libgtk-4-1 libadwaita-1-0 libgtk4-layer-shell0 librsvg2-common adwaita-icon-theme fontconfig curl bzip2 wl-clipboard wtype

# Fedora
sudo dnf install pipewire gtk4 libadwaita gtk4-layer-shell librsvg2 adwaita-icon-theme fontconfig curl bzip2 wl-clipboard wtype

# Arch
sudo pacman -S --needed pipewire alsa-lib wtype wl-clipboard gtk4 libadwaita gtk4-layer-shell fontconfig curl
```

```bash
tar -xzf yawp-*-linux-x86_64.tar.gz
yawp-*-linux-x86_64/install
```

The installer uses the system's `gtk4-layer-shell` when present and installs the bundled fallback copy on
distributions (such as Ubuntu 24.04 and Linux Mint 22) that do not package it. After upgrading your
distribution to a newer release that packages `libgtk4-layer-shell0`, re-run `install` so the system library
replaces the bundled fallback.

### From source

```bash
# Arch
sudo pacman -S --needed base-devel git curl rustup clang pipewire alsa-lib wtype wl-clipboard gtk4 libadwaita gtk4-layer-shell fontconfig
# Debian 13 / Ubuntu 26.04
sudo apt install build-essential git curl bzip2 ca-certificates pkg-config rustup clang libclang-dev \
  libpipewire-0.3-dev libasound2-dev libgtk-4-dev libadwaita-1-dev libgtk4-layer-shell-dev fontconfig wtype wl-clipboard
# Ubuntu 24.04 (does not package gtk4-layer-shell; build via scripts/package below)
sudo apt install build-essential git curl bzip2 ca-certificates pkg-config clang libclang-dev meson ninja-build jq \
  libwayland-dev wayland-protocols libpipewire-0.3-dev libasound2-dev libgtk-4-dev libadwaita-1-dev fontconfig xclip xdotool wl-clipboard
```

```bash
git clone https://github.com/bebhuvan/yawp && cd yawp
scripts/fetch sherpa-onnx-lib     # the speech engine, checked against its SHA-256
cargo build --release --locked
scripts/install                   # copies it into ~/.local, for you only
```

On Ubuntu 24.04 (where `gtk4-layer-shell` is not in `apt`), build and install with `scripts/package` instead, which
fetches and builds the pinned `gtk4-layer-shell` automatically:

```bash
scripts/fetch sherpa-onnx-lib gtk4-layer-shell
BUNDLE_LAYER_SHELL=1 scripts/package
tar -xzf target/package/yawp-*-linux-x86_64.tar.gz -C /tmp
/tmp/yawp-*-linux-x86_64/install
```

### First run

Open **yawp** from your app launcher. It offers to download a speech model: **Parakeet Accurate** (661 MB,
uses about 1.5 GB of memory) or **Parakeet Fast** (108 MB, about 0.5 GB). A download that is cut off for a
moment goes on where it stopped. While yawp runs, the model itself stays in memory (about 1.1 GB for Accurate,
0.3 GB for Fast), so the first dictation after a long break is as quick as the rest. Then, in Preferences:

- **General › Start at login** keeps yawp ready in the background (uses `systemd --user` on GNOME, KDE,
  and systemd-managed sessions, or `~/.config/autostart/` on Cinnamon, Xfce, MATE, and plain X11).
- **General › Automatic pasting** (on GNOME / KDE Wayland) lets you grant the one-time desktop pasting
  permission up front.
- **Shortcut** lets you configure both **hold-to-talk** and **press-to-start, press-to-stop**.

### Bind a key

yawp supports **both** styles of voice typing — with either a single key or a key combination:

- **Hold to talk:** hold the key while speaking, release to type (`yawp-ctl start` on press, `yawp-ctl stop` on release).
- **Press to start, press to stop:** press once to talk, press again to stop and type (`yawp-ctl toggle`).

**Ubuntu 26.04 (GNOME 48+), KDE Plasma 6, and Hyprland:** open **Preferences › Shortcut › Desktop shortcuts › Choose…**
to bind both *Hold to talk* and *Press to start, press to stop* directly through the desktop's native shortcut dialog.

**Ubuntu 24.04 (GNOME 46), Linux Mint (Cinnamon), and Xfce:** open your desktop's *Settings › Keyboard › Custom Shortcuts*
and bind any key or combination to `~/.local/bin/yawp-ctl toggle`.

**Hyprland (`hyprland.conf`):**

```ini
# Hold to talk (single key or combo like SUPER, H)
bind  = , F9, exec, yawp-ctl start
bindr = , F9, exec, yawp-ctl stop
# Press to start, press to stop
bind  = SHIFT, F9, exec, yawp-ctl toggle
```

**Sway / i3:**

```text
# Hold to talk
bindsym --no-repeat F9 exec yawp-ctl start
bindsym --release F9 exec yawp-ctl stop
# Press to start, press to stop
bindsym Shift+F9 exec yawp-ctl toggle
```

`yawp-ctl` is a tiny program that starts at once; `yawp start` does the same but loads the whole app first.
Prefer a key without modifiers when holding to talk: text typed while Ctrl or Super is still held can trigger
shortcuts. A recording stops by itself after 10 minutes. You can start the next one while the last is still being written.

**If shortcuts do nothing**, `~/.local/bin` is probably not in your desktop's `PATH`: use the full path,
`~/.local/bin/yawp-ctl` (Preferences › Shortcut copies the full path automatically when needed). **If yawp does
not start at login on plain Hyprland or Sway**, add `exec-once = yawp daemon` (Hyprland) or `exec yawp daemon`
(Sway) to its config. `journalctl --user -u yawp` shows what happened, never your words.

## Install on Android

A voice keyboard, a floating button that types into any app, and a quick-note tile. It needs Android 8 or
newer and a 64-bit ARM phone; Parakeet Accurate is a 661 MB download and wants about 2 GB of free memory.

Download `yawp-<version>-android-arm64.apk` from the [latest release](https://github.com/bebhuvan/yawp/releases/latest)
and open it on the phone. Android asks you to allow installs from the app you opened it with, because it does not come
from a store. Once installed, yawp walks you through the microphone, a model, and switching on the keyboard. It does
not update itself: install a newer download over it, and everything in it stays. To build it yourself, see
[android/README.md](android/README.md).

## Use

| Command | What it does |
| --- | --- |
| `yawp` | Open the window, starting yawp if it is not running |
| `yawp daemon` | Run in the background, waiting for the shortcut (what the login service runs) |
| `yawp-ctl start` / `stop` / `toggle` / `cancel` | Control the running yawp |
| `yawp-ctl note` | Start a note, or stop and save it: kept (starred) in history or, with a Page open, added to it at its cursor; never typed |
| `yawp-ctl paste-last` | Paste the last completed dictation again into the focused window |
| `yawp fetch [NAME...]` | List models (including custom ones), or download and verify them |
| `yawp transcribe FILE.wav...` | Print the text of 16 kHz WAV files |
| `yawp bench [--live [--pause S] [--join S]] [--vocabulary FILE] DIR` | Accuracy and speed over `DIR/*.wav` with `.txt` references |

In the window, the round record button beside the line records a **note**: nothing is typed, the text goes
straight into history, starred so the history setting never removes it. Type to search (every word
must match), click a dictation to copy it, star the ones to keep, and export what is shown as
Markdown, plain text, JSON or CSV from the menu.

Text reaches the focused window by pasting: yawp puts it on the clipboard, presses Shift+Insert,
and half a second later puts back what you had copied, as plain text if it had formatting. A copied password is cleared
instead of being put back.

Preferences:

- **General**: the recording pill; the pause that ends a phrase; the **microphone** (one that is
  not connected, such as switched-off earbuds, falls back to the system default, and so does one that gives no sound
  for 5 seconds; the desk names the one in use while it listens); soft sounds (**Make a little noise**)
  when recording starts and stops; spoken commands (**Take orders**: `new paragraph`, `new line`, `scratch that`)
  and optional filler-word removal (**Lose the ums**: `um`, `uh`, `er`, `hmm`); how long history is kept (yawp asks
  before a shorter time deletes anything);
  **appearance** (light, dark or the desktop's); start at login; decoder threads.
- **Unfinished recordings** (under General, when there are any): live recordings spool to disk
  every ~2 s (`0600`) and are deleted on clean finish or cancel. If the microphone drops out,
  decoding fails, or yawp is killed mid-recording, the audio is recovered here so you can try it
  again with whichever model is chosen now; audio is never kept for a dictation that worked.
- **Pages & Polish**: long-form writing (journal, blog posts, book chapters) stored as plain `.md`
  files in `~/Documents/yawp` (or pointed directly at an Obsidian vault or Syncthing folder).
  A new page opens at once as "Untitled"; its title is its file's name and can change at any time.
  Folders are optional and one level deep: real folders beside your pages, which any page, or a dictation
  from Home, can be moved into. Deleting a folder keeps its pages.
  **Today's journal** opens the page for today, kept as `Journal/<date>.md`; "Journal" above the list of pages
  shows every day, the latest first.
  Home shows each page once, among your dictations, and what you say into a page is kept only there.
  Recording a note while a Page is open puts the words where the cursor was when you began, or
  over the selection; at the end of the page they are a new paragraph. **Undo** takes back the last
  passage, until you edit the page again. Optional on-demand
  **AI Polish** runs only when clicked (on selected text or the whole page, with 1-click Revert)
  via either an OpenAI-compatible HTTP endpoint (BYOK: OpenRouter, Gemini, OpenAI, Ollama) or a
  local CLI pipe (`stdin` → `stdout`).
  **Auto-clean** (under General) uses the same provider to tidy every dictation before it is typed; if
  the provider fails, is slow or returns something odd, your words are typed as heard. The API key is kept as plain text
  in `settings.json`, readable only by you; to keep it elsewhere, enter `$NAME` to use an environment
  variable (for the login service, set it in `~/.config/environment.d/`).
- **Words**: your vocabulary, the names and terms Parakeet listens for and Auto-clean spells right
  (Latin letters only: Parakeet cannot write other scripts), each with what it is misheard as, if
  anything; and replacements, what to write instead of something else, such as
  `my address` → `12 Main Street`. When you correct a name in a page right after saying it, yawp offers
  to remember it here. Mishearings and replacements are matched as whole words in any case (preserving Indic virama/nukta marks);
  leave the right side empty to drop a word, such as `um`.

| File | Holds |
| --- | --- |
| `~/.config/yawp/settings.json` | Your choices: model, history length, pause, threads, pill, Pages & Polish |
| `~/.config/autostart/io.github.bebhuvan.Yawp.desktop` | Login autostart on desktops without `graphical-session.target` |
| `~/.local/state/yawp/portal-token` | Single-use XDG `RemoteDesktop` restore token (`0600`, GNOME / KDE Wayland) |
| `~/.local/share/yawp/history.jsonl` | Dictations, one per line, readable only by you |
| `~/.local/share/yawp/models/` | Downloaded and custom models |
| `~/.local/share/yawp/unfinished/` | Audio of failed or interrupted dictations, until tried again or deleted |
| `~/Documents/yawp/` | Plain-Markdown long-form Pages (configurable, Obsidian/Syncthing-ready) |

Models: `parakeet-110m` (Parakeet Fast, the default), `parakeet-v2` (Parakeet Accurate, English),
`parakeet-v3` (Parakeet Multilingual, 25 European languages), and `nemotron-3.5` (Nemotron Streaming,
40 languages including Hindi, live words as you speak). You can also place any compatible
`sherpa-onnx` model directory (with a `kind` file naming `parakeet`, `nemo_ctc`, `canary`,
`cohere_transcribe`, `whisper`, `moonshine`, `sense_voice`, or `qwen3_asr`) under
`~/.local/share/yawp/models/<name>/` and select it in Preferences › Models.

## Measure it yourself

```bash
scripts/voice-test record            # read the 40 sentences in voice-test/ aloud, about 10 minutes
scripts/voice-test run parakeet-v2   # word error rate, without and with voice-test/vocabulary.txt
```

The recordings stay in `~/.local/share/yawp/bench/my-voice`, readable only by you. For the public set:

```bash
LIVE=1 EVERY=10 scripts/bench librispeech-test-clean parakeet-110m parakeet-v2
```

It downloads and checks whatever is missing, then prints accuracy, the wait after speech ends, speed and
memory, with the machine, power state and load. `LIVE=1` decodes while "listening", as the app does;
`EVERY=N` uses every Nth recording; `THREADS=N` sets decoder threads. On a busy computer the waits mean
little; the accuracy does not change.

## Develop

`scripts/verify` is the one quality gate (format, lints as errors, tests, dependency audit, shell
checks); CI runs it, and the Android tests, on every push. Tools are pinned in `mise.toml` (`mise install`). Enable the
secret-scanning pre-commit hook once per clone: `git config core.hooksPath .githooks`.

```text
core/          the Linux app's logic without a desktop: engine, live phrase decoding,
               history search and export, spoken commands/text, scoring
ctl/           yawp-ctl, the small shortcut program, and the socket both ends speak over
linux/         the Linux app: background service, microphone, pasting,
               models, settings, history, Pages, AI Polish transforms, benchmark
linux/src/ui/  the Desk window, Pages editor, preferences, recording pill, stylesheets
android/       the Android app: keyboard, floating button, notes. Kotlin, with the same rules
               as core/ written again (DECISIONS.md D37)
scripts/       fetch (build inputs and datasets), bench, voice-test, verify, install, package
voice-test/    sentences and vocabulary for measuring accuracy on your own voice
dist/          systemd unit, launcher entry, icon
```

Before changing anything, read [DECISIONS.md](DECISIONS.md) (why it is built this way) and
[LEARNINGS.md](LEARNINGS.md) (what surprised us). [CONTRIBUTING.md](CONTRIBUTING.md) says what a change
needs.

### Release

1. Set the same version in `Cargo.toml` and `android/app/build.gradle.kts` (raise `versionCode` too), and
   date the entry in `CHANGELOG.md`.
2. Push to a branch named `try-download`. CI builds the portable Linux archive on Ubuntu 24.04, checks its ELF
   ABI floor, and installs it on fresh Ubuntu 24.04, Ubuntu 26.04, Debian 13, Arch, and Fedora containers,
   transcribing a recording and opening the window. Look at the pictures it leaves.
3. Push a tag such as `v1.0.0`. CI does the same again and puts the archive in a draft release.
4. Build and sign the Android app on your own computer ([android/README.md](android/README.md)), add it to
   the draft as `yawp-<version>-android-arm64.apk` with its `.sha256`, and publish.
5. Bring `main` up to the tag. The site changes with it.

The site, <https://bebhuvan.github.io/yawp/>, is the plain files in `docs/`, served by GitHub Pages from `main`.
To see it locally: `python3 -m http.server -d docs`.

The Android signing key must never be lost or shared: without it, people cannot update the app they have.

## Licence

[MIT](LICENSE). The speech models, engine and typeface have licences of their own, listed with thanks in
[THIRD-PARTY.md](THIRD-PARTY.md).
