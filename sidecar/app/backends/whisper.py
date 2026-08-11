from __future__ import annotations

import logging
import os
import threading
import time
from typing import Optional, Union

import numpy as np
from faster_whisper import WhisperModel

from .. import config
from ..asr import BackendCapabilities, Segment, TranscriptResult


log = logging.getLogger("voice.asr")


# Use more of the user's cores. Default in CT2 is 4; we have 14 threads on
# this machine. Allow override via env.
_CPU_THREADS = int(os.environ.get("VOICE_CPU_THREADS", "8"))
_BEAM_SIZE_OVERRIDE = os.environ.get("VOICE_BEAM_SIZE")


class FasterWhisperBackend:
    """faster-whisper backend. Lazy-loads the model on first use."""

    capabilities = BackendCapabilities(
        timestamps=True,
        confidence=True,
        hotwords=True,
        multilingual=True,
    )

    def __init__(
        self,
        model_name: str = config.DEFAULT_MODEL,
        device: str = config.DEFAULT_DEVICE,
        compute_type: str = config.DEFAULT_COMPUTE_TYPE,
    ):
        self.model_name = model_name
        self.device = device
        self.compute_type = compute_type
        self._model: Optional[WhisperModel] = None
        self._lock = threading.Lock()

    @property
    def name(self) -> str:
        return f"faster-whisper:{self.model_name}"

    @property
    def loaded(self) -> bool:
        return self._model is not None

    def preload(self) -> None:
        """Force model download + load. Safe to call from a background thread."""
        self._ensure_loaded()

    def _ensure_loaded(self) -> WhisperModel:
        if self._model is None:
            with self._lock:
                if self._model is None:
                    self._model = WhisperModel(
                        self.model_name,
                        device=self.device,
                        compute_type=self.compute_type,
                        cpu_threads=_CPU_THREADS,
                        num_workers=1,
                    )
        return self._model

    def transcribe(
        self,
        audio_path: Union[str, np.ndarray],
        language: Optional[str] = None,
        initial_prompt: Optional[str] = None,
        profile: str = "balanced",
        hotwords: list[str] | None = None,
    ) -> TranscriptResult:
        model = self._ensure_loaded()
        t0 = time.perf_counter()
        beam_size = (
            int(_BEAM_SIZE_OVERRIDE)
            if _BEAM_SIZE_OVERRIDE
            else {"fast": 1, "balanced": 1, "accurate": 5}.get(profile, 1)
        )
        segments, info = self._decode(
            model,
            audio_path,
            language=language,
            initial_prompt=initial_prompt,
            beam_size=beam_size,
            hotwords=hotwords,
        )

        # Balanced mode spends extra compute only on an uncertain first pass.
        # This protects everyday latency while rescuing names and difficult
        # acoustic conditions.
        if profile == "balanced" and beam_size < 5 and _is_uncertain(segments):
            retry, retry_info = self._decode(
                model,
                audio_path,
                language=language,
                initial_prompt=initial_prompt,
                beam_size=5,
                hotwords=hotwords,
            )
            if _segment_score(retry) > _segment_score(segments):
                segments, info = retry, retry_info

        parts = [segment.text for segment in segments]
        full_text = " ".join(parts).strip()
        elapsed = time.perf_counter() - t0
        duration = float(info.duration)
        rtf = (duration / elapsed) if elapsed > 0 else 0
        log.info(
            "transcribe: audio=%.2fs cpu=%.2fs rtf=%.1fx chars=%d profile=%s beam=%d",
            duration,
            elapsed,
            rtf,
            len(full_text),
            profile,
            beam_size,
        )
        return TranscriptResult(
            text=full_text,
            language=info.language,
            duration=duration,
            model=self.name,
            segments=segments,
        )

    def _decode(
        self,
        model: WhisperModel,
        audio_path: Union[str, np.ndarray],
        *,
        language: Optional[str],
        initial_prompt: Optional[str],
        beam_size: int,
        hotwords: list[str] | None,
    ):
        segments_iter, info = model.transcribe(
            audio_path,
            language=language,
            initial_prompt=initial_prompt,
            hotwords=", ".join(hotwords or []) or None,
            beam_size=beam_size,
            best_of=1,
            temperature=0.0,
            vad_filter=True,
            vad_parameters={"min_silence_duration_ms": 500, "speech_pad_ms": 250},
            condition_on_previous_text=False,
            without_timestamps=False,
        )

        segments: list[Segment] = []
        for seg in segments_iter:
            text = seg.text.strip()
            if not text:
                continue
            segments.append(
                Segment(
                    start=seg.start,
                    end=seg.end,
                    text=text,
                    avg_logprob=getattr(seg, "avg_logprob", None),
                    no_speech_prob=getattr(seg, "no_speech_prob", None),
                    compression_ratio=getattr(seg, "compression_ratio", None),
                )
            )
        return segments, info


def _segment_score(segments: list[Segment]) -> float:
    if not segments:
        return float("-inf")
    probs = [s.avg_logprob for s in segments if s.avg_logprob is not None]
    compression = [s.compression_ratio for s in segments if s.compression_ratio is not None]
    return (sum(probs) / len(probs) if probs else -2.0) - (
        max(0.0, max(compression, default=0.0) - 2.4)
    )


def _is_uncertain(segments: list[Segment]) -> bool:
    if not segments:
        return False
    probs = [s.avg_logprob for s in segments if s.avg_logprob is not None]
    no_speech = [s.no_speech_prob for s in segments if s.no_speech_prob is not None]
    compression = [s.compression_ratio for s in segments if s.compression_ratio is not None]
    return (
        (probs and sum(probs) / len(probs) < -0.85)
        or max(no_speech, default=0.0) > 0.65
        or max(compression, default=0.0) > 2.4
    )
