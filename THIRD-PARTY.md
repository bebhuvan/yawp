# Third-party work in yawp

yawp itself is MIT (see [LICENSE](LICENSE)). It would not exist without these.

## Speech models (downloaded when you choose them, not included)

| Model | By | Licence |
| --- | --- | --- |
| [Parakeet TDT 0.6B v2](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v2) and [v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) | NVIDIA | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| [Parakeet TDT-CTC 110M](https://huggingface.co/nvidia/parakeet-tdt_ctc-110m) | NVIDIA | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| [Nemotron 3.5 ASR Streaming 0.6B](https://huggingface.co/nvidia/nemotron-3.5-asr-streaming-0.6b) | NVIDIA | [OpenMDW-1.1](https://openmdw.ai/license/1-1/) |
| [Silero VAD](https://github.com/snakers4/silero-vad) | Silero Team | MIT |

yawp uses the sherpa-onnx project's conversions of these models to the ONNX format, with 8-bit numbers.

## Built into both apps

| Component | By | Licence |
| --- | --- | --- |
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) | the k2-fsa project | Apache-2.0 |
| [ONNX Runtime](https://github.com/microsoft/onnxruntime) | Microsoft | MIT |
| Matching names by sound, adapted from [Hex](https://github.com/anomalyco/hex) | Christopher Langton | MIT ([text](licenses/hex.txt)) |
| [Albert Sans](https://github.com/usted/Albert-Sans) typeface, in both apps and on the website | The Albert Sans Project Authors | SIL Open Font License 1.1 ([text](linux/src/ui/fonts/OFL.txt)) |

sherpa-onnx in turn contains [kaldi-native-fbank](https://github.com/csukuangfj/kaldi-native-fbank),
[kaldi-decoder](https://github.com/k2-fsa/kaldi-decoder), [kaldifst](https://github.com/k2-fsa/kaldifst) with OpenFst,
kaldi-native-io, kaldi-hmm-gmm and simple-sentencepiece (all Apache-2.0),
[kissfft](https://github.com/mborgerding/kissfft) (BSD-3-Clause),
[utf8proc](https://github.com/JuliaStrings/utf8proc) (MIT and the Unicode licence) and
[Eigen](https://gitlab.com/libeigen/eigen) (MPL-2.0, unchanged). Their full texts are in [licenses/](licenses). The Linux
archive carries them in `THIRD-PARTY-LICENSES.txt`, together with the licence texts published with each Rust
library (seven publish none; the file names them and their licence), and the Android app among its assets.

## Linux app

Rust libraries, each at the exact version in `Cargo.lock`; `cargo deny list` prints every licence, all
of them permissive. The app uses the system's GTK 4 and libadwaita (LGPL-2.1-or-later), gtk4-layer-shell
(MIT, [text](licenses/gtk4-layer-shell.txt); bundled as a fallback in the Linux archive for distributions
that do not package it) and PipeWire (MIT), and runs `wtype` (MIT), `wl-clipboard` (GPL-3.0-or-later),
`xclip` (GPL-2.0-or-later) or `xdotool` (BSD-3-Clause) as separate programs when available.

## Android app

Kotlin, AndroidX and Jetpack Compose (Apache-2.0) and Apache Commons Compress (Apache-2.0).

## Measuring

[LibriSpeech](https://www.openslr.org/12) (CC BY 4.0) is downloaded by the benchmark, not included.
