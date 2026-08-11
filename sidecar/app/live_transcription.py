"""Bounded live-ASR sessions with safe fallback to batch transcription."""

from __future__ import annotations

import logging
import queue
import threading
import time
import uuid
from collections.abc import Callable

import numpy as np

from .asr import ASRBackend, StreamingASRSession, TranscriptResult


log = logging.getLogger("voice.streaming")
_STOP = object()
_CANCEL = object()
_token_lock = threading.Lock()
_tokens: dict[str, tuple[float, TranscriptResult]] = {}
_TOKEN_TTL_SECONDS = 90.0


def retain_result(result: TranscriptResult) -> str:
    """Retain a final stream result until its matching WAV upload arrives."""
    token = uuid.uuid4().hex
    now = time.monotonic()
    with _token_lock:
        expired = [key for key, (deadline, _) in _tokens.items() if deadline <= now]
        for key in expired:
            _tokens.pop(key, None)
        _tokens[token] = (now + _TOKEN_TTL_SECONDS, result)
    return token


def consume_result(token: str | None) -> TranscriptResult | None:
    if not token:
        return None
    with _token_lock:
        item = _tokens.pop(token, None)
    if item is None or item[0] <= time.monotonic():
        return None
    return item[1]


class LiveController:
    """Keep ASR work out of realtime microphone callbacks.

    A bounded queue is intentional. If the recognizer cannot keep up, the
    controller marks the result unusable and callers fall back to the complete
    recorded WAV rather than returning a transcript with missing audio.
    """

    def __init__(
        self,
        backend: ASRBackend,
        *,
        on_partial: Callable[[str], None] | None = None,
        max_chunks: int = 64,
    ):
        start_stream = getattr(backend, "start_stream", None)
        if not backend.capabilities.streaming or not callable(start_stream):
            raise ValueError("backend does not implement streaming")
        self.id = uuid.uuid4().hex
        self._queue: queue.Queue = queue.Queue(maxsize=max_chunks)
        self._done = threading.Event()
        self._result: TranscriptResult | None = None
        self._error: Exception | None = None
        self._dropped = 0
        self._sample_rate: int | None = None
        self._session: StreamingASRSession = start_stream(on_partial or (lambda _: None))
        self._thread = threading.Thread(
            target=self._run,
            name=f"yawp-live-{self.id[:8]}",
            daemon=True,
        )
        self._thread.start()

    @classmethod
    def create(
        cls,
        backend: ASRBackend,
        **kwargs,
    ) -> LiveController | None:
        if not backend.capabilities.streaming or not callable(
            getattr(backend, "start_stream", None)
        ):
            return None
        try:
            return cls(backend, **kwargs)
        except Exception:
            log.warning("live ASR unavailable; using batch fallback", exc_info=True)
            return None

    @property
    def dropped_chunks(self) -> int:
        return self._dropped

    def push(self, audio: np.ndarray, sample_rate: int) -> bool:
        if self._done.is_set() or audio.size == 0:
            return False
        chunk = np.asarray(audio, dtype=np.float32).reshape(-1).copy()
        if not np.all(np.isfinite(chunk)):
            self._dropped += 1
            return False
        if self._sample_rate is None:
            self._sample_rate = sample_rate
        elif self._sample_rate != sample_rate:
            self._dropped += 1
            return False
        try:
            self._queue.put_nowait((chunk, sample_rate))
            return True
        except queue.Full:
            self._dropped += 1
            return False

    def finish(self, timeout: float = 30.0) -> TranscriptResult | None:
        self._signal(_STOP, timeout=min(timeout, 2.0))
        if not self._done.wait(timeout):
            log.error("live ASR finalization timed out session_id=%s", self.id)
            return None
        if self._error is not None:
            log.warning(
                "live ASR failed session_id=%s error=%s",
                self.id,
                self._error,
            )
            return None
        if self._dropped:
            log.warning(
                "live ASR discarded session_id=%s dropped_chunks=%d",
                self.id,
                self._dropped,
            )
            return None
        return self._result

    def cancel(self) -> None:
        self._discard_pending()
        self._signal(_CANCEL, timeout=0.5)
        self._done.wait(2.0)

    def _signal(self, value: object, *, timeout: float) -> None:
        try:
            self._queue.put(value, timeout=timeout)
        except queue.Full:
            self._dropped += 1
            self._discard_pending()
            try:
                self._queue.put_nowait(value)
            except queue.Full:
                pass

    def _discard_pending(self) -> None:
        while True:
            try:
                self._queue.get_nowait()
            except queue.Empty:
                return

    def _run(self) -> None:
        started = time.perf_counter()
        try:
            while True:
                item = self._queue.get()
                if item is _STOP:
                    self._result = self._session.finish()
                    break
                if item is _CANCEL:
                    self._session.cancel()
                    break
                audio, sample_rate = item
                self._session.add_audio(audio, sample_rate)
        except Exception as error:
            self._error = error
            try:
                self._session.cancel()
            except Exception:
                pass
        finally:
            log.info(
                "live ASR ended session_id=%s elapsed=%.2fs dropped=%d ok=%s",
                self.id,
                time.perf_counter() - started,
                self._dropped,
                self._result is not None and self._error is None,
            )
            self._done.set()
