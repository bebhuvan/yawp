from __future__ import annotations

from dataclasses import dataclass, field
from collections.abc import Callable
from typing import Protocol, Optional

import numpy as np


@dataclass(frozen=True)
class BackendCapabilities:
    streaming: bool = False
    timestamps: bool = False
    confidence: bool = False
    hotwords: bool = False
    multilingual: bool = False


@dataclass
class Segment:
    start: float
    end: float
    text: str
    avg_logprob: float | None = None
    no_speech_prob: float | None = None
    compression_ratio: float | None = None


@dataclass
class TranscriptResult:
    text: str
    language: str
    duration: float
    model: str
    segments: list[Segment] = field(default_factory=list)


class StreamingASRSession(Protocol):
    """One live, single-source transcription session."""

    def add_audio(self, audio: np.ndarray, sample_rate: int) -> None: ...

    def finish(self) -> TranscriptResult: ...

    def cancel(self) -> None: ...


class ASRBackend(Protocol):
    name: str
    capabilities: BackendCapabilities

    def transcribe(
        self,
        audio_path: str,
        language: Optional[str] = None,
        initial_prompt: Optional[str] = None,
        profile: str = "balanced",
        hotwords: list[str] | None = None,
    ) -> TranscriptResult: ...

    def start_stream(
        self,
        on_partial: Callable[[str], None],
    ) -> StreamingASRSession: ...


_registry: dict[str, ASRBackend] = {}


def register(backend: ASRBackend) -> None:
    _registry[backend.name] = backend


def get(name: str) -> ASRBackend:
    if name not in _registry:
        raise KeyError(f"Backend not registered: {name}")
    return _registry[name]


def available() -> list[str]:
    return list(_registry.keys())


def describe() -> list[dict]:
    return [
        {"name": backend.name, **backend.capabilities.__dict__}
        for backend in _registry.values()
    ]
