# ASR quality evaluation

Yawp chooses defaults using real dictation, not model-card headline numbers.
Create a private JSONL manifest containing manually corrected clips:

```json
{"audio":"clips/short-command.wav","text":"Open the release checklist."}
{"audio":"clips/project-name.wav","text":"Add Bhuvanesh and Yawp to the project notes."}
```

Keep the corpus private if the recordings contain personal information. Include
short and long dictation, names, technical vocabulary, noise, quick speech, and
different microphone conditions. Fifty clips is enough for an initial model
decision; one hundred or more gives a more stable comparison.

Run the same corpus through candidate models:

```bash
sidecar/.venv/bin/python tools/evaluate_asr.py corpus/manifest.jsonl \
  --models base.en,small.en,large-v3-turbo \
  --profile balanced \
  --hotwords Yawp,Bhuvanesh,PipeWire
```

The report includes corpus word error rate, median and p95 wall time, and median
realtime throughput. A release-default model must also be checked for peak RAM,
first-load time, named-entity accuracy, punctuation, hallucinations, and license.
Do not add a backend to the default install based only on its publisher's test
set.
