#!/usr/bin/env python3
"""Evaluate Yawp ASR backends against a user-owned JSONL corpus.

Each line in the manifest is:
  {"audio": "/absolute/or/manifest-relative.wav", "text": "ground truth"}
"""

from __future__ import annotations

import argparse
import json
import re
import statistics
import sys
import time
from dataclasses import asdict, dataclass
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "sidecar"))

from app.runtime import make_backend  # noqa: E402


_WORD = re.compile(r"[^\W_]+(?:['’][^\W_]+)?", re.UNICODE)


@dataclass
class Score:
    model: str
    profile: str
    clips: int
    words: int
    errors: int
    wer: float
    median_wall_sec: float
    p95_wall_sec: float
    median_rtfx: float


def words(text: str) -> list[str]:
    return [match.group(0).casefold().replace("’", "'") for match in _WORD.finditer(text)]


def edit_distance(reference: list[str], hypothesis: list[str]) -> int:
    previous = list(range(len(hypothesis) + 1))
    for row, expected in enumerate(reference, start=1):
        current = [row]
        for column, actual in enumerate(hypothesis, start=1):
            current.append(
                min(
                    current[-1] + 1,
                    previous[column] + 1,
                    previous[column - 1] + (expected != actual),
                )
            )
        previous = current
    return previous[-1]


def percentile(values: list[float], fraction: float) -> float:
    ordered = sorted(values)
    return ordered[round((len(ordered) - 1) * fraction)]


def load_manifest(path: Path) -> list[dict]:
    clips = []
    for line_number, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if not raw.strip():
            continue
        item = json.loads(raw)
        audio = Path(item["audio"]).expanduser()
        if not audio.is_absolute():
            audio = path.parent / audio
        if not audio.exists():
            raise FileNotFoundError(f"manifest line {line_number}: {audio}")
        clips.append({"audio": audio.resolve(), "text": str(item["text"])})
    if not clips:
        raise ValueError("manifest contains no clips")
    return clips


def evaluate(model_name: str, profile: str, clips: list[dict], hotwords: list[str]) -> Score:
    backend = make_backend(model_name)
    backend.preload()
    total_words = 0
    total_errors = 0
    wall_times = []
    speeds = []
    for index, clip in enumerate(clips, 1):
        started = time.perf_counter()
        result = backend.transcribe(
            str(clip["audio"]),
            profile=profile,
            hotwords=hotwords,
        )
        wall = time.perf_counter() - started
        reference = words(clip["text"])
        hypothesis = words(result.text)
        errors = edit_distance(reference, hypothesis)
        total_words += len(reference)
        total_errors += errors
        wall_times.append(wall)
        speeds.append(result.duration / wall if wall else 0.0)
        print(
            f"[{model_name} {index}/{len(clips)}] "
            f"errors={errors}/{len(reference)} wall={wall:.2f}s",
            file=sys.stderr,
        )
    return Score(
        model=model_name,
        profile=profile,
        clips=len(clips),
        words=total_words,
        errors=total_errors,
        wer=total_errors / total_words if total_words else 0.0,
        median_wall_sec=statistics.median(wall_times),
        p95_wall_sec=percentile(wall_times, 0.95),
        median_rtfx=statistics.median(speeds),
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("--models", default="base.en,small.en")
    parser.add_argument("--profile", choices=("fast", "balanced", "accurate"), default="balanced")
    parser.add_argument("--hotwords", default="", help="Comma-separated vocabulary bias")
    parser.add_argument("--json", action="store_true", help="Emit machine-readable JSON")
    args = parser.parse_args()

    clips = load_manifest(args.manifest.resolve())
    hotwords = [word.strip() for word in args.hotwords.split(",") if word.strip()]
    scores = [
        evaluate(model.strip(), args.profile, clips, hotwords)
        for model in args.models.split(",")
        if model.strip()
    ]
    if args.json:
        print(json.dumps([asdict(score) for score in scores], indent=2))
    else:
        print("model\tprofile\tclips\tWER\tmedian_s\tp95_s\tmedian_RTFx")
        for score in scores:
            print(
                f"{score.model}\t{score.profile}\t{score.clips}\t{score.wer:.3f}\t"
                f"{score.median_wall_sec:.2f}\t{score.p95_wall_sec:.2f}\t"
                f"{score.median_rtfx:.1f}"
            )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
