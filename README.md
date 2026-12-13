# yawp

Fast, private voice typing. Hold a key, speak, let go: your words are typed into whatever window
has focus. Speech recognition runs entirely on your own computer: no account, no cloud, no
network after setup, nothing stored.

Linux (Wayland) today. Android next, built on the same core.

## Why it is fast

- **The model stays loaded.** A small daemon holds it in memory; pressing the key costs
  milliseconds, not the seconds a model takes to load.
- **It transcribes while you speak.** A voice-activity detector finds each pause, and the phrase
  before it is decoded while you are already saying the next one. When you let go, only the last
  phrase is left, so the wait stays short however long you talk.
- **Nothing in the way.** One native binary, no browser engine, no Python, no resampling (the
  sound server delivers 16 kHz audio directly), text typed straight through the Wayland
  virtual-keyboard protocol.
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

Needs a Wayland compositor, PipeWire, `wtype`, and to build: Rust, `clang`, and PipeWire
development headers (Arch: `pacman -S rust clang pipewire wtype`).

```bash
git clone https://github.com/bebhuvan/yawp && cd yawp
scripts/fetch --list                                # what can be downloaded
scripts/fetch sherpa-onnx-lib parakeet-110m silero-vad
cargo build --release && install -Dm755 target/release/yawp ~/.local/bin/yawp
```

`scripts/fetch` checks every download against the SHA-256 recorded in `assets.tsv` and refuses
anything else. Models go to `~/.local/share/yawp/models`.

Start the daemon now and at every login:

```bash
cp dist/yawp.service ~/.config/systemd/user/ && systemctl --user enable --now yawp
journalctl --user -u yawp -f                        # shows timings, never your words
```

The service needs the session's `WAYLAND_DISPLAY`; desktops started through `uwsm` (Omarchy,
recent Hyprland setups) provide it. Otherwise run
`systemctl --user import-environment WAYLAND_DISPLAY` once per login.

### Bind a key

Hold-to-talk on Hyprland (`hyprland.conf` syntax):

```ini
bind  = , F9, exec, yawp start
bindr = , F9, exec, yawp stop
```

Or one key that toggles: `bind = , F9, exec, yawp toggle`. `yawp cancel` throws a recording away.
Prefer a key without modifiers: text typed while a modifier is still held could trigger shortcuts.

## Use

| Command | What it does |
| --- | --- |
| `yawp daemon [--model NAME] [--threads N] [--pause S]` | Load the model and wait for commands |
| `yawp start` / `stop` / `toggle` / `cancel` | Control the daemon |
| `yawp transcribe FILE.wav...` | Print the text of 16 kHz WAV files |
| `yawp bench [--live [--pause S]] DIR` | Accuracy and speed over `DIR/*.wav` with `.txt` references |

Models: `parakeet-110m` (default, fastest), `parakeet-v2` (most accurate English),
`parakeet-v3` (25 European languages). Fetch one with `scripts/fetch NAME`, then pass
`--model NAME` to the daemon (in `dist/yawp.service`).

## Benchmark

```bash
LIVE=1 EVERY=10 scripts/bench librispeech-test-clean parakeet-110m parakeet-v2   # the table above
scripts/bench librispeech-test-clean parakeet-110m       # whole test set, whole-utterance decoding
```

Downloads and verifies whatever is missing, converts the test set once, and prints word error
rate, the wait after speech ends (median and 95th percentile), speed and peak memory per model,
with the machine, power state and load. `LIVE=1` decodes phrase by phrase as the daemon does,
`EVERY=N` uses every Nth utterance, `THREADS=N` sets decoder threads.

## Develop

`scripts/verify` is the one quality gate (format, lints as errors, tests, dependency audit, shell
checks); CI runs it on every push. Tools are pinned in `mise.toml` (`mise install`). Enable the
secret-scanning pre-commit hook once per clone: `git config core.hooksPath .githooks`.

```text
core/      what every platform shares: engine, live phrase decoding, text, scoring
linux/     daemon, microphone, control socket, typing, benchmark
scripts/   fetch (verified downloads), bench, verify
dist/      systemd unit
```

Before changing anything, read [DECISIONS.md](DECISIONS.md) (why it is built this way) and
[LEARNINGS.md](LEARNINGS.md) (what surprised us).

## Licence

MIT. Models carry their own licences (Parakeet: CC BY 4.0, by NVIDIA; Silero VAD: MIT);
LibriSpeech is CC BY 4.0.
