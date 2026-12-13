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
- **Benchmark on a quiet machine.** Timings taken while other heavy work runs are only
  provisional; publish numbers from a run where `uptime` load is near zero.

## Speech engine

- **`sherpa-onnx-sys` downloads native code at build time without a checksum.** It honours
  `SHERPA_ONNX_ARCHIVE_DIR`, which we point at a verified copy (DECISIONS.md D5).
- **A model newer than the engine fails quietly.** Cohere Transcribe 2 Nano loaded without error
  on sherpa-onnx 2.0.3, printed "Return an empty result" to stderr and produced empty text. A
  new model is only trusted after `scripts/bench` shows a sensible word error rate.
- **The first decode is slow.** ONNX Runtime does one-off setup on the first run, so the daemon
  and the benchmark both decode one throwaway clip before doing real work.
