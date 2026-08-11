"""Optional Moonshine v2 backend for lean, low-latency English ASR."""

from __future__ import annotations

import json
import logging
import os
import threading
import time
from pathlib import Path
from collections.abc import Callable
from typing import Optional

import numpy as np
import soundfile as sf

from ..asr import BackendCapabilities, Segment, TranscriptResult


log = logging.getLogger("voice.asr")
MODEL_ID = "moonshine-v2-en"


class MoonshineBackend:
    capabilities = BackendCapabilities(streaming=True, timestamps=True)

    def __init__(self, model_dir: str | None = None, model_arch: int | None = None):
        self.model_name = MODEL_ID
        configured = model_dir or os.environ.get("VOICE_MOONSHINE_MODEL_DIR")
        self.model_dir = Path(configured).expanduser() if configured else None
        self.model_arch = model_arch
        self._model = None
        self._lock = threading.Lock()

    @property
    def name(self) -> str:
        return f"moonshine:{self.model_name}"

    @property
    def loaded(self) -> bool:
        return self._model is not None

    def preload(self) -> None:
        self._ensure_loaded()

    def _resolve(self) -> tuple[Path, int]:
        directory = self.model_dir or (
            Path.home() / ".local/share/yawp/models/moonshine-v2-en"
        )
        if not directory.is_dir():
            raise FileNotFoundError(
                "Moonshine model not found. Download an English model with "
                "`python -m moonshine_voice.download --language en`, then set "
                "VOICE_MOONSHINE_MODEL_DIR."
            )
        arch = self.model_arch
        if arch is None and os.environ.get("VOICE_MOONSHINE_MODEL_ARCH"):
            arch = int(os.environ["VOICE_MOONSHINE_MODEL_ARCH"])
        manifest = directory / "yawp-model.json"
        if arch is None and manifest.exists():
            arch = int(json.loads(manifest.read_text())["model_arch"])
        if arch is None:
            raise RuntimeError(
                "Moonshine model architecture is unknown. Set "
                "VOICE_MOONSHINE_MODEL_ARCH or add yawp-model.json containing "
                '`{"model_arch": <number>}` to the model directory.'
            )
        return directory, arch

    def _ensure_loaded(self):
        if self._model is None:
            with self._lock:
                if self._model is None:
                    try:
                        from moonshine_voice import Transcriber
                    except ImportError as error:
                        raise RuntimeError(
                            "Moonshine support requires the optional "
                            "requirements-moonshine.txt dependencies."
                        ) from error
                    directory, arch = self._resolve()
                    self._model = Transcriber(
                        model_path=str(directory), model_arch=arch
                    )
        return self._model

    def transcribe(
        self,
        audio_path: str,
        language: Optional[str] = None,
        initial_prompt: Optional[str] = None,
        profile: str = "balanced",
        hotwords: list[str] | None = None,
    ) -> TranscriptResult:
        del language, initial_prompt, profile, hotwords
        model = self._ensure_loaded()
        audio, sample_rate = sf.read(audio_path, dtype="float32", always_2d=True)
        rms = np.sqrt(np.mean(np.square(audio), axis=0))
        mono = audio[:, int(np.argmax(rms))]
        started = time.perf_counter()
        transcript = model.transcribe_without_streaming(mono, sample_rate)
        elapsed = time.perf_counter() - started
        lines = list(getattr(transcript, "lines", transcript or []))
        lines.sort(key=lambda line: float(getattr(line, "start_time", 0.0)))
        segments = [
            Segment(
                start=float(getattr(line, "start_time", 0.0)),
                end=float(getattr(line, "start_time", 0.0))
                + float(getattr(line, "duration", 0.0)),
                text=str(getattr(line, "text", "")).strip(),
            )
            for line in lines
            if str(getattr(line, "text", "")).strip()
        ]
        duration = len(mono) / sample_rate if sample_rate else 0.0
        text = " ".join(segment.text for segment in segments)
        log.info(
            "transcribe(moonshine): audio=%.2fs cpu=%.2fs rtf=%.1fx chars=%d",
            duration,
            elapsed,
            duration / elapsed if elapsed else 0.0,
            len(text),
        )
        return TranscriptResult(
            text=text,
            language="en",
            duration=duration,
            model=self.name,
            segments=segments,
        )

    def start_stream(self, on_partial: Callable[[str], None]):
        return _MoonshineStreamingSession(self._ensure_loaded(), self.name, on_partial)


class _MoonshineStreamingSession:
    def __init__(self, transcriber, model_name: str, on_partial: Callable[[str], None]):
        self._stream = transcriber.create_stream(update_interval=0.5)
        self._model_name = model_name
        self._on_partial = on_partial
        self._lines: dict[float, Segment] = {}
        self._listener = _MoonshineListener(self)
        self._stream.add_listener(self._listener)
        self._stream.start()
        self._finished = False

    def add_audio(self, audio: np.ndarray, sample_rate: int) -> None:
        self._stream.add_audio(audio, sample_rate)

    def update_line(self, line) -> None:
        text = str(getattr(line, "text", "")).strip()
        start = float(getattr(line, "start_time", getattr(line, "start", 0.0)))
        duration = float(getattr(line, "duration", 0.0))
        if text:
            self._lines[start] = Segment(start=start, end=start + duration, text=text)
        else:
            self._lines.pop(start, None)
        self._on_partial(" ".join(item.text for item in self._segments()))

    def finish(self) -> TranscriptResult:
        if not self._finished:
            self._stream.stop()
            self._finished = True
        try:
            self._stream.remove_listener(self._listener)
        except Exception:
            pass
        segments = self._segments()
        duration = max((segment.end for segment in segments), default=0.0)
        return TranscriptResult(
            text=" ".join(segment.text for segment in segments),
            language="en",
            duration=duration,
            model=self._model_name,
            segments=segments,
        )

    def cancel(self) -> None:
        if not self._finished:
            self._stream.stop()
            self._finished = True
        try:
            self._stream.remove_listener(self._listener)
        except Exception:
            pass

    def _segments(self) -> list[Segment]:
        return [self._lines[key] for key in sorted(self._lines)]


class _MoonshineListener:
    def __init__(self, session: _MoonshineStreamingSession):
        self._session = session

    def on_line_started(self, event) -> None:
        self._session.update_line(event.line)

    def on_line_updated(self, event) -> None:
        self._session.update_line(event.line)

    def on_line_text_changed(self, event) -> None:
        self._session.update_line(event.line)

    def on_line_completed(self, event) -> None:
        self._session.update_line(event.line)
